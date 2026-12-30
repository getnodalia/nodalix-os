import json
import re
import unittest
from pathlib import Path
from tools.versioning import to_pkgver

ROOT = Path(__file__).resolve().parents[1]


class NodalixStorePackagingTests(unittest.TestCase):
    def test_store_is_a_required_component_built_from_this_repository(self):
        pkgbuild = (ROOT / "packaging/nodalix-store/PKGBUILD").read_text(encoding="utf-8")
        script = (ROOT / "tools/build-packages.sh").read_text(encoding="utf-8")
        self.assertIn('source=("nodalix-store-$pkgver.tar.zst")', pkgbuild)
        self.assertIn('inject_sha256 "$store_dir/PKGBUILD"', script)
        self.assertIn("cargo fetch --locked", pkgbuild)
        self.assertIn("cargo build --frozen --release -p nodalix-store-app", pkgbuild)
        self.assertIn("'nodalix-nxpm'", pkgbuild)
        components = json.loads((ROOT / "release/components.json").read_text(encoding="utf-8"))
        row = next(item for item in components["components"] if item["package"] == "nodalix-store")
        self.assertTrue(row["required"])
        self.assertEqual(row["version"], (ROOT / "VERSION").read_text().strip())
        self.assertEqual(to_pkgver(row["version"]), re.search(r"^pkgver=(.+)$", pkgbuild, re.M).group(1))
        self.assertIn("nodalix-store", (ROOT / "iso/installer/packages.txt").read_text(encoding="utf-8").split())
        self.assertIn('"nodalix-store"', (ROOT / "packaging/nodalix-release/PKGBUILD").read_text(encoding="utf-8"))

    def test_the_source_archive_carries_everything_the_build_reads(self):
        script = (ROOT / "tools/build-packages.sh").read_text(encoding="utf-8")
        self.assertIn("--exclude='apps/target' apps nxpm/share", script)
        crate = ROOT / "apps/tienda/crates/tienda/src"
        for source in crate.glob("*.rs"):
            for path in re.findall(r'include_(?:str|bytes)!\(\s*"([^"]+)"', source.read_text(encoding="utf-8")):
                target = (source.parent / path).resolve()
                self.assertTrue(target.is_file(), path)
                relative = target.relative_to(ROOT)
                self.assertTrue(relative.parts[0] == "apps" or relative.parts[:2] == ("nxpm", "share"), path)

    def test_store_answers_the_shell_search_and_the_name_the_system_knows(self):
        pkgbuild = (ROOT / "packaging/nodalix-store/PKGBUILD").read_text(encoding="utf-8")
        data = ROOT / "apps/tienda/data"
        entry = (data / "os.nodalix.Store.desktop").read_text(encoding="utf-8")
        opens = re.search(r"(?m)^MimeType=(.*)$", entry).group(1).strip(";").split(";")
        for handler in re.findall(r"(?:x-scheme-handler|application)/[\w+.\-]+", pkgbuild):
            self.assertIn(handler, opens)
        self.assertIn('const APP_ID: &str = "os.nodalix.Store";',
                      (ROOT / "apps/tienda/crates/tienda/src/main.rs").read_text(encoding="utf-8"))
        provider = (data / "os.nodalix.Store.search-provider.ini").read_text(encoding="utf-8")
        service = (data / "os.nodalix.Store.SearchProvider.service").read_text(encoding="utf-8")
        self.assertIn("BusName=os.nodalix.Store.SearchProvider", provider)
        self.assertIn("Name=os.nodalix.Store.SearchProvider", service)
        self.assertIn("usr/share/gnome-shell/search-providers/", pkgbuild)
        self.assertIn("usr/share/dbus-1/services/", pkgbuild)

    def test_store_builds_in_the_release_script(self):
        script = (ROOT / "tools/build-packages.sh").read_text(encoding="utf-8")
        self.assertIn('makepkg_one "$store_dir"', script)

    def test_store_becomes_the_default_for_software_links(self):
        pkgbuild = (ROOT / "packaging/nodalix-store/PKGBUILD").read_text(encoding="utf-8")
        self.assertIn("os.nodalix.Store.desktop", pkgbuild)
        self.assertIn("usr/share/applications/mimeapps.list", pkgbuild)
        self.assertNotIn("etc/xdg", pkgbuild)
        for handler in ("x-scheme-handler/appstream", "application/vnd.flatpak.ref"):
            self.assertIn(handler, pkgbuild)


if __name__ == "__main__":
    unittest.main()
