"""Vinilo is a first-party icon in both system styles, including on upgrade."""

import hashlib
from pathlib import Path
import runpy
import subprocess
import tempfile
import unittest
import xml.etree.ElementTree as ET


ROOT = Path(__file__).resolve().parents[1]
PACKAGE = ROOT / "packaging/nodalix-colloid-icons"
VINILO = "dev.danielmiguelt.Vinilo.svg"


class ViniloPackageTests(unittest.TestCase):
    def test_dock_sizes_keep_the_plate_record_and_note_distinct(self):
        import gi
        gi.require_version("GdkPixbuf", "2.0")
        from gi.repository import GdkPixbuf

        # Sample interiors in viewBox coordinates, away from antialiased edges.
        # Cristal has a light plate and a coloured disc. Plano reverses them.
        for size in (32, 48, 96):
            for style in ("glass", "flat"):
                with self.subTest(style=style, size=size):
                    path = PACKAGE / f"vinilo-{style}.svg"
                    image = GdkPixbuf.Pixbuf.new_from_file_at_scale(str(path), size, size, True)
                    self.assertTrue(image.get_has_alpha())
                    pixels = image.get_pixels()

                    def sample(x, y):
                        start = (y * size // 256) * image.get_rowstride() + (x * size // 256) * 4
                        return pixels[start:start + 4]

                    self.assertEqual(sample(0, 0)[3], 0)
                    plate, record, note = sample(128, 29), sample(128, 80), sample(117, 145)
                    for pixel in (plate, record, note):
                        self.assertEqual(pixel[3], 255)
                    light, coloured = ((plate, note), (record,)) if style == "glass" else ((record,), (plate, note))
                    for pixel in light:
                        self.assertGreater(min(pixel[:3]), 220)
                    for red, green, blue, _ in coloured:
                        self.assertGreater(red, 200)
                        self.assertGreater(red - max(green, blue), 80)

    def test_artwork_is_pinned_and_has_two_distinct_styles(self):
        names = subprocess.check_output(
            ["bash", "-ec", 'source "$1"; for i in 1 2; do '
             'echo "${source[i]} ${sha256sums[i]}"; done', "test", PACKAGE / "PKGBUILD"],
            text=True,
        ).splitlines()
        build = (ROOT / "tools/build-packages.sh").read_text()
        for style, entry in zip(("glass", "flat"), names, strict=True):
            name, digest = entry.split()
            self.assertEqual(name, f"vinilo-{style}.svg")
            self.assertIn(name, build)
            data = (PACKAGE / name).read_bytes()
            self.assertEqual(hashlib.sha256(data).hexdigest(), digest)
            svg = ET.fromstring(data)
            self.assertEqual(svg.attrib["viewBox"], "0 0 256 256")
            self.assertEqual(svg.find(".//{*}linearGradient") is not None, style == "glass")

    def test_upgrade_replaces_aliases_and_keeps_music_player_artwork(self):
        with tempfile.TemporaryDirectory() as tmp:
            theme = Path(tmp)
            apps = theme / "apps/scalable"
            apps.mkdir(parents=True)
            (theme / "index.theme").write_text("[Icon Theme]\nDirectories=apps/scalable\n")
            generic = apps / "gnome-music.svg"
            generic.write_bytes(b"generic")
            icon, alias = apps / VINILO, apps / "vinilo.svg"
            icon.symlink_to(generic.name)
            alias.symlink_to(VINILO)
            for style in ("glass", "flat"):
                artwork = PACKAGE / f"vinilo-{style}.svg"
                for _ in range(2):
                    subprocess.run(
                        ["bash", "-ec", 'source "$1"; '
                         'gtk-update-icon-cache() { touch "${!#}/refreshed"; }; '
                         '_install_vinilo "$2" "$3"', "test", PACKAGE / "PKGBUILD", theme, artwork],
                        check=True,
                    )
                    self.assertTrue((theme / "refreshed").is_file())
                    (theme / "refreshed").unlink()
                    self.assertFalse(icon.is_symlink())
                    self.assertEqual(icon.stat().st_mode & 0o777, 0o644)
                    self.assertEqual(icon.read_bytes(), artwork.read_bytes())
                    self.assertEqual(alias.readlink(), Path(VINILO))
                    self.assertEqual(generic.read_bytes(), b"generic")
                alias.unlink()
                icon.unlink()  # The beta 3 flat theme has no Vinilo entry.

    def test_missing_artwork_fails_before_removing_existing_icon(self):
        with tempfile.TemporaryDirectory() as tmp:
            theme = Path(tmp)
            apps = theme / "apps/scalable"
            apps.mkdir(parents=True)
            (theme / "index.theme").touch()
            icon = apps / VINILO
            icon.write_bytes(b"previous")
            result = subprocess.run(
                ["bash", "-ec", 'source "$1"; _install_vinilo "$2" "$2/missing.svg"',
                 "test", PACKAGE / "PKGBUILD", theme],
            )
            self.assertNotEqual(result.returncode, 0)
            self.assertEqual(icon.read_bytes(), b"previous")

    def test_installed_icons_reject_old_colloid_alias_or_duplicate(self):
        verify = runpy.run_path(str(ROOT / "tools/ci-verify-install.py"))["verify_vinilo_icons"]
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for theme, style in (("Nodalix-Icons", "glass"), ("Nodalix-Icons-Flat", "flat")):
                apps = root / "usr/share/icons" / theme / "apps/scalable"
                apps.mkdir(parents=True)
                (apps / VINILO).write_bytes((PACKAGE / f"vinilo-{style}.svg").read_bytes())
                (apps / "vinilo.svg").symlink_to(VINILO)
            verify(root)
            icon = apps / VINILO
            icon.write_bytes((PACKAGE / "vinilo-glass.svg").read_bytes())
            with self.assertRaisesRegex(RuntimeError, "distinct"):
                verify(root)
            icon.unlink()
            (apps / "gnome-music.svg").write_bytes(b"generic")
            icon.symlink_to("gnome-music.svg")
            with self.assertRaisesRegex(RuntimeError, "Missing native"):
                verify(root)
