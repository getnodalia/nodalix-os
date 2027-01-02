"""Check the real packaging function and its handoff to the live installer."""
import hashlib
import json
from pathlib import Path
import runpy
import subprocess
import tempfile
import unittest

from seat_fixture import stage_seat

ROOT = Path(__file__).resolve().parents[1]
BUILD = runpy.run_path(str(ROOT / "tools/build-iso.py"))
POLICY = runpy.run_path(str(ROOT / "iso/installer/release_policy.py"))
VERSION = (ROOT / "VERSION").read_text().strip()


class NativeSessionPackageTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.work = Path(tmp.name)
        self.profile = self.work / "profile"
        self.payload = self.profile / "airootfs/usr/share/nodalix-installer"
        assets = self.payload / "packages"
        assets.mkdir(parents=True)
        self.manifest = assets / "nodalix-manifest.json"
        self.archive = assets / f"nodalix-session-{VERSION.replace('-', '')}-2-x86_64.pkg.tar.zst"
        self.stage = self.work / "stage"
        self.row = dict(id="native-session", package="nodalix-session", version=VERSION,
                        asset=self.archive.name, required=True, restart="system")
        self.info = dict(version=VERSION, channel=POLICY["iso_channel"](VERSION), components=[self.row])

    def test_installed_and_preview_sessions_require_the_x11_bridge_and_menu_runtime(self):
        for recipe in ("packaging/nodalix-session/PKGBUILD", "compositor/packaging/PKGBUILD"):
            with self.subTest(recipe=recipe):
                dependencies = subprocess.check_output(
                    ["bash", "-eu", "-c", 'source "$1"; printf "%s\n" "${depends[@]}"',
                     "dependencies", ROOT / recipe], text=True,
                ).splitlines()
                for package in ("xwayland-satellite", "xorg-xwayland", "python-gobject"):
                    self.assertIn(package, dependencies)

    def test_packaged_desktop_is_the_one_used_by_the_iso(self):
        root = self.work / "pkg"
        source = self.work / "src"
        bins = source / "target/release"
        bins.mkdir(parents=True)
        root.mkdir()
        stage_seat(source / 'seat')
        for directory in ("gnome", "compositor"):
            (source / directory).symlink_to(ROOT / directory)
        for part in BUILD["SESSION_PARTS"]:
            file = bins / ("nodalix-" + part)
            file.write_text("test " + part)
            file.chmod(0o755)
        subprocess.run(["bash", "-eu", "-c",
                        'srcdir=$1; pkgdir=$2; source "$3"; package',
                        "package", source, root, ROOT / "packaging/nodalix-session/PKGBUILD"], check=True)
        subprocess.run(["bsdtar", "--zstd", "-cf", self.archive, "-C", root, "usr", "etc"], check=True)
        self.row.update(size=self.archive.stat().st_size, sha256=BUILD["sha256"](self.archive))
        self.manifest.write_text(json.dumps(self.info))
        POLICY["verify_release"](self.info, VERSION)
        BUILD["unpack_session"](self.profile, self.stage)
        BUILD["stage_native_session"](self.profile, self.stage)
        actual = json.loads((self.payload / "native-session.json").read_text())
        self.assertEqual(len(actual), 40)
        menu = "usr/lib/nodalix/shell/nodalix-appmenu"
        self.assertIn(menu, actual)
        self.assertEqual((root/menu).read_bytes(), (ROOT/"compositor/data/nodalix-appmenu").read_bytes())
        for name, digest in actual.items():
            self.assertEqual(digest, hashlib.sha256((root / name).read_bytes()).hexdigest())
        entry = root / "usr/share/wayland-sessions/nodalix-native.desktop"
        self.assertIn("Exec=/usr/lib/nodalix/shell/nodalix-compositor --session", entry.read_text().splitlines())
        self.assertFalse((root / "usr/share/wayland-sessions/nodalix.desktop").exists())
        self.archive.write_bytes(b"corrupt")
        with self.assertRaisesRegex(ValueError, "checksum"):
            BUILD["unpack_session"](self.profile, self.work / "altered")

    def test_reject_partial_ambiguous_or_mismatched_session(self):
        for rows in ([], [self.row, self.row], [dict(self.row, required=False)],
                     [dict(self.row, restart="none")], [dict(self.row, version="0.7.0")],
                     [dict(self.row, asset="../" + self.archive.name)],
                     [dict(self.row, package="nodalix-session-preview")]):
            with self.subTest(rows=rows), self.assertRaises(ValueError):
                POLICY["session_component"](dict(self.info, components=rows), VERSION)

    def test_installed_session_requires_linkable_programs_and_direct_wayland_entry(self):
        from unittest.mock import patch
        verify = runpy.run_path(str(ROOT / "tools/ci-verify-install.py"))["verify_native_session"]
        binaries = self.work / "usr/lib/nodalix/shell"
        binaries.mkdir(parents=True)
        for part in BUILD["SESSION_PARTS"]:
            program = binaries / ("nodalix-" + part)
            program.touch()
            program.chmod(0o755)
        entry = self.work / "usr/share/wayland-sessions/nodalix-native.desktop"
        entry.parent.mkdir(parents=True)
        entry.write_bytes((ROOT / "compositor/data/nodalix-native.desktop").read_bytes())
        bridge = self.work / "usr/bin"
        bridge.mkdir(parents=True)
        for tool in ("xwayland-satellite", "Xwayland", "sway", "swaymsg"):
            program = bridge / tool
            program.touch()
            program.chmod(0o755)
        with patch("subprocess.run") as check, patch("subprocess.check_output", return_value="") as ldd:
            verify(self.work)
            check.assert_called_once_with(["pacman", "-Qk", "nodalix-session"], check=True)
            self.assertEqual(ldd.call_count, 13)
            ldd.return_value = "libmissing.so => not found"
            with self.assertRaisesRegex(RuntimeError, "Unresolved"):
                verify(self.work)
            ldd.return_value = ""
            (binaries / "nodalix-lock").chmod(0o644)
            with self.assertRaisesRegex(RuntimeError, "nodalix-lock"):
                verify(self.work)
            (bridge / "xwayland-satellite").unlink()
            with self.assertRaisesRegex(RuntimeError, "Missing X11 bridge"):
                verify(self.work)
            entry.write_text("Exec=gnome-shell\n")
            with self.assertRaisesRegex(RuntimeError, "compositor"):
                verify(self.work)
