"""Nodalix application picker and desktop entry compatibility."""
import subprocess
import tempfile
import unittest
from pathlib import Path

from test_nodalix_shell import MODULE, ROOT, fixture


class AppViewTests(unittest.TestCase):
    def test_preflight_guards_all_picker_hooks(self):
        for filename, needle, _, _ in MODULE.APP_HOOKS:
            with self.subTest(hook=needle), tempfile.TemporaryDirectory() as temp:
                root = Path(temp)
                fixture(root)
                path = root / "js/ui" / filename
                path.write_text(path.read_text() + needle)
                original = {p: p.read_bytes() for p in (root / "js").rglob("*.js")}
                with self.assertRaisesRegex(ValueError, "app picker anchor"):
                    MODULE.prepare(root, ROOT / "gnome/nodalix-shell")
                self.assertFalse((root / "js/nodalix").exists())
                for p, contents in original.items():
                    self.assertEqual(p.read_bytes(), contents)

    def test_bundled_picker_preserves_host_fallback(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            fixture(root)
            MODULE.prepare(root, ROOT / "gnome/nodalix-shell")
            self.assertIn("nodalix/appview.js", (root / "js/js-resources.gresource.xml").read_text())
            self.assertEqual((root / "js/nodalix/appview.js").read_bytes(),
                             (ROOT / "gnome/nodalix-shell/appview.js").read_bytes())
            favorites = (root / "js/ui/appFavorites.js").read_text()
            self.assertIn("NodalixApps.resolveIds(global.settings.get_strv", favorites)
            display = (root / "js/ui/appDisplay.js").read_text()
            self.assertIn("NodalixApps.redisplay(this", display)
            self.assertIn("const oldApps = this._orderedItems.slice()", display)
            self.assertEqual(display.count("NodalixApps.resolveIds("), 7)

    def test_grid_folders_and_aliases(self):
        subprocess.run(["node", str(ROOT / "tests/appview.cjs")],
                       check=True, cwd=ROOT / "gnome/nodalix-shell")
