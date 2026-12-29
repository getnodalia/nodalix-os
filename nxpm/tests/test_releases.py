import io
import json
import os
import shutil
import struct
import subprocess
import tarfile
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest import mock

from nxpm import appicon
from nxpm.backends import releases
from nxpm.backends.appimage import AppImageBackend
from nxpm.errors import NxpmError

PNG = (
    b"\x89PNG\r\n\x1a\n" + struct.pack(">I", 13) + b"IHDR" + struct.pack(">II", 256, 256) + b"\x08\x06\x00\x00\x00"
)
SQUASHFS = shutil.which("mksquashfs") and shutil.which("unsquashfs")
SHARE = Path(__file__).resolve().parents[1] / "share"


def fake_appimage(folder: Path, files: dict[str, bytes], links: dict[str, str] | None = None) -> Path:
    """A Type-2 AppImage: a bare ELF header with the marker, then a real squashfs image."""

    root = folder / "root"
    root.mkdir()
    for name, data in files.items():
        (root / name).parent.mkdir(parents=True, exist_ok=True)
        (root / name).write_bytes(data)
    for name, target in (links or {}).items():
        os.symlink(target, root / name)
    image = folder / "image.sqfs"
    subprocess.run(["mksquashfs", str(root), str(image), "-noappend", "-quiet"], check=True, capture_output=True)
    header = bytearray(64)
    header[:11] = b"\x7fELF\x02\x01\x01\x00AI\x02"
    struct.pack_into("<Q", header, 40, 64)
    result = folder / "Example.AppImage"
    result.write_bytes(bytes(header) + image.read_bytes())
    shutil.rmtree(root)
    return result


def entry(**changes) -> dict:
    base = {"id": "example", "name": "Example", "group": "dev", "repo": "example/app", "asset": "Example-{version}.AppImage"}
    base.update(changes)
    return base


class Response(io.BytesIO):
    headers: dict = {}


class Opener:
    def __init__(self, files: dict[str, bytes]):
        self.files = files

    def open(self, request, timeout=0):
        return Response(self.files[request.full_url.rsplit("/", 1)[1]])


class ReleaseCase(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        environment = mock.patch.dict(
            os.environ,
            {
                "HOME": str(self.root),
                "NXPM_APPLICATIONS_DIR": str(self.root / "Applications"),
                "XDG_DATA_HOME": str(self.root / "share"),
                "XDG_STATE_HOME": str(self.root / "state"),
            },
        )
        environment.start()
        self.addCleanup(environment.stop)
        self.tag = "v1.2.0"

    def backend(self, row: dict, files: dict[str, bytes], digest: str = ""):
        catalog = self.root / "release-apps.json"
        catalog.write_text(json.dumps({"apps": [row]}), encoding="utf-8")

        def payload(repo, release, opener, assets=True):
            found = []
            for name in files:
                asset = {"name": name, "browser_download_url": f"https://github.com/{repo}/releases/download/{self.tag}/{name}"}
                if digest:
                    asset["digest"] = digest
                found.append(asset)
            return {"tag_name": self.tag, "assets": found}

        patch = mock.patch.object(releases, "release_payload", payload)
        patch.start()
        self.addCleanup(patch.stop)
        return releases.ReleaseBackend(catalog=catalog, opener=Opener(files), clock=lambda: 0.0)

    def menu(self) -> str:
        return (self.root / "share/applications/os.nodalix.nxpm.release-example.desktop").read_text(encoding="utf-8")

    def leftovers(self) -> list[str]:
        return [
            str(path.relative_to(self.root))
            for folder in ("Applications", "share")
            for path in (self.root / folder).rglob("*")
            if path.is_file()
        ]


class CatalogueTests(unittest.TestCase):
    def test_every_shipped_entry_is_well_formed_and_has_an_icon(self):
        rows = json.loads((SHARE / "release-apps.json").read_text(encoding="utf-8"))["apps"]
        loaded = releases.load_entries(SHARE / "release-apps.json")
        self.assertEqual(sorted(loaded), sorted(row["id"] for row in rows))
        for slug in loaded:
            self.assertGreater(appicon.png_size(SHARE / "app-icons" / f"{slug}.png"), 0, slug)
        for slug in ("claude", "chatgpt", "vscode"):
            self.assertGreater(appicon.png_size(SHARE / "app-icons" / f"{slug}.png"), 0, slug)

    def test_entries_that_could_leave_their_folder_are_dropped(self):
        bad = [
            entry(id="../x"),
            entry(repo="not-a-repo"),
            entry(asset="../Example.AppImage"),
            entry(asset="Example.deb"),
            entry(group="nope"),
            entry(kind="archive", asset="x.tar.gz", binary="../bin/x"),
            entry(kind="archive", asset="x.tar.gz", binary="/usr/bin/x"),
            entry(kind="archive", asset="x.tar.gz", binary="bin/x", icon="../x.png"),
            entry(kind="script"),
        ]
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "catalog.json"
            for row in bad:
                path.write_text(json.dumps({"apps": [row]}), encoding="utf-8")
                self.assertEqual(releases.load_entries(path), {}, row)


@unittest.skipUnless(SQUASHFS, "needs squashfs-tools")
class AppImageTests(ReleaseCase):
    def image(self, **extra) -> bytes:
        folder = self.root / "build"
        shutil.rmtree(folder, ignore_errors=True)
        folder.mkdir()
        menu = (
            b"[Desktop Entry]\nType=Application\nName=Ignored\nExec=AppRun %U\nIcon=example\n"
            b"StartupWMClass=Example\nMimeType=x-scheme-handler/example;x-scheme-handler/https;text/html;\n"
        )
        files = {"example.desktop": menu, "usr/share/icons/hicolor/256x256/apps/example.png": PNG}
        files.update(extra)
        return fake_appimage(folder, files, {".DirIcon": "usr/share/icons/hicolor/256x256/apps/example.png"}).read_bytes()

    def test_install_gives_the_app_its_own_icon_and_remove_leaves_nothing(self):
        backend = self.backend(entry(), {"Example-1.2.0.AppImage": self.image()})
        backend.apply("release:example", "install", lambda *_: None)
        menu = self.menu()
        self.assertIn("Name=Example\n", menu)
        self.assertIn("Icon=nxpm-release-example\n", menu)
        self.assertIn("StartupWMClass=Example\n", menu)
        self.assertIn("Categories=Development;\n", menu)
        # Its own links only: the browser's stay with the browser.
        self.assertIn("MimeType=x-scheme-handler/example;\n", menu)
        self.assertIn(' %U\n', menu)
        self.assertTrue((self.root / "share/icons/hicolor/256x256/apps/nxpm-release-example.png").is_file())
        self.assertTrue(os.access(self.root / "Applications/release-example.AppImage", os.X_OK))
        [package] = backend.list_installed()
        self.assertEqual((package.version, package.update), ("1.2.0", False))
        # The imported-files source does not list it a second time.
        self.assertEqual(AppImageBackend().list_installed(), [])
        backend.apply("release:example", "remove", lambda *_: None)
        self.assertEqual(backend.list_installed(), [])
        self.assertEqual(self.leftovers(), [])

    def test_a_new_release_is_offered_and_installed(self):
        files = {"Example-1.2.0.AppImage": self.image()}
        self.backend(entry(), files).apply("release:example", "install", lambda *_: None)
        self.tag = "v1.3.0"
        files = {"Example-1.3.0.AppImage": self.image()}
        backend = self.backend(entry(), files)
        [package] = backend.list_updates()
        self.assertEqual((package.version, package.available_version), ("1.2.0", "1.3.0"))
        backend.apply("release:example", "update", lambda *_: None)
        self.assertEqual(backend.list_installed()[0].version, "1.3.0")

    def test_a_download_that_does_not_match_its_digest_is_not_installed(self):
        backend = self.backend(entry(), {"Example-1.2.0.AppImage": self.image()}, digest="sha256:" + "0" * 64)
        with self.assertRaisesRegex(NxpmError, "SHA-256"):
            backend.apply("release:example", "install", lambda *_: None)
        self.assertEqual(self.leftovers(), [])

    def test_a_file_that_is_not_an_appimage_is_not_installed(self):
        backend = self.backend(entry(), {"Example-1.2.0.AppImage": b"#!/bin/sh\n"})
        with self.assertRaisesRegex(NxpmError, "not an AppImage"):
            backend.apply("release:example", "install", lambda *_: None)
        self.assertEqual(self.leftovers(), [])

    def test_the_arm_build_is_not_taken_for_the_file_named(self):
        backend = self.backend(entry(), {"Example-1.2.0-arm64.AppImage": b""})
        with self.assertRaisesRegex(NxpmError, "does not carry"):
            backend.apply("release:example", "install", lambda *_: None)

    def test_an_icon_link_cannot_leave_the_image(self):
        folder = self.root / "build"
        folder.mkdir()
        image = fake_appimage(folder, {}, {".DirIcon": "../../../../etc/hostname", "up.png": "/etc/hostname"})
        with tempfile.TemporaryDirectory() as temporary:
            self.assertIsNone(appicon.read_appimage(image, Path(temporary)).icon)

    def test_an_imported_appimage_gets_its_icon_too(self):
        source = self.root / "Downloaded.AppImage"
        source.write_bytes(self.image())
        backend = AppImageBackend()
        package = backend.import_file("appimage", str(source), lambda *_: None)
        key = package.id.split(":", 1)[1]
        icon = self.root / f"share/icons/hicolor/256x256/apps/nxpm-{key}.png"
        self.assertTrue(icon.is_file())
        backend.apply(package.id, "remove", lambda *_: None)
        self.assertFalse(icon.exists())


class ArchiveTests(ReleaseCase):
    ROW = dict(kind="archive", asset="example.tar.gz", binary="example/bin/run", icon="example/icon.png")

    def tar(self, members: dict[str, bytes], link: tuple[str, str] | None = None) -> bytes:
        output = io.BytesIO()
        with tarfile.open(fileobj=output, mode="w:gz") as archive:
            for name, data in members.items():
                info = tarfile.TarInfo(name)
                info.size = len(data)
                archive.addfile(info, io.BytesIO(data))
            if link:
                info = tarfile.TarInfo(link[0])
                info.type = tarfile.SYMTYPE
                info.linkname = link[1]
                archive.addfile(info)
        return output.getvalue()

    def test_an_archive_is_unpacked_with_its_icon_and_removed(self):
        data = self.tar({"example/bin/run": b"\x7fELF", "example/icon.png": PNG})
        backend = self.backend(entry(**self.ROW), {"example.tar.gz": data})
        backend.apply("release:example", "install", lambda *_: None)
        program = self.root / "Applications/release-example.app/example/bin/run"
        self.assertTrue(os.access(program, os.X_OK))
        self.assertIn(f'Exec="{program}"\n', self.menu())
        self.assertIn("Icon=nxpm-release-example\n", self.menu())
        backend.apply("release:example", "remove", lambda *_: None)
        self.assertEqual(self.leftovers(), [])

    def test_archives_that_reach_outside_are_refused(self):
        outside = self.root / "outside"
        for data in (
            self.tar({"../outside": b"x", "example/bin/run": b"x"}),
            self.tar({"example/bin/run": b"x"}, link=("example/escape", "../../../../etc")),
        ):
            backend = self.backend(entry(**self.ROW), {"example.tar.gz": data})
            with self.assertRaisesRegex(NxpmError, "safely"):
                backend.apply("release:example", "install", lambda *_: None)
            self.assertFalse(outside.exists())
            self.assertEqual(self.leftovers(), [])

    def test_zip_files_keep_the_run_bit_and_refuse_paths_and_links(self):
        row = entry(kind="archive", asset="example.zip", binary="run_{version}")

        def packed(name: str, mode: int) -> bytes:
            output = io.BytesIO()
            with zipfile.ZipFile(output, "w") as archive:
                info = zipfile.ZipInfo(name)
                info.external_attr = mode << 16
                archive.writestr(info, b"\x7fELF")
            return output.getvalue()

        backend = self.backend(row, {"example.zip": packed("run_1.2.0", 0o100755)})
        backend.apply("release:example", "install", lambda *_: None)
        self.assertTrue(os.access(self.root / "Applications/release-example.app/run_1.2.0", os.X_OK))
        backend.apply("release:example", "remove", lambda *_: None)
        for data in (packed("../outside", 0o100644), packed("run_1.2.0", 0o120777)):
            backend = self.backend(row, {"example.zip": data})
            with self.assertRaisesRegex(NxpmError, "safely"):
                backend.apply("release:example", "install", lambda *_: None)
            self.assertFalse((self.root / "outside").exists())
            self.assertEqual(self.leftovers(), [])

    def test_an_archive_without_the_program_is_not_installed(self):
        backend = self.backend(entry(**self.ROW), {"example.tar.gz": self.tar({"other": b"x"})})
        with self.assertRaisesRegex(NxpmError, "does not contain"):
            backend.apply("release:example", "install", lambda *_: None)
        self.assertEqual(self.leftovers(), [])

    def test_a_tag_with_a_prefix_gives_the_version(self):
        self.tag = "App-4.0.2"
        backend = self.backend(entry(tag_prefix="App-"), {"Example-4.0.2.AppImage": b""})
        self.assertEqual(backend.details("release:example").available_version, "4.0.2")


if __name__ == "__main__":
    unittest.main()
