"""GTK apps that do not use NDL get NDL's window buttons, and the person's own gtk.css stays theirs."""
import importlib.util
import re
import sys
import types
import unittest
import xml.etree.ElementTree as ElementTree
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
CONTROLS = ROOT / "gnome/session/window-controls"
STYLESHEET = CONTROLS / "window-controls.css"
NDL = ROOT / "gnome/control-center/ndl"
ROLES = ("minimize", "maximize", "restore", "close")


def preferences():
    gi = types.ModuleType("gi")
    gi.repository = types.ModuleType("gi.repository")
    gi.repository.Gio = gi.repository.GLib = object()
    spec = importlib.util.spec_from_file_location("window_preferences", ROOT / "gnome/migration/user_preferences.py")
    module = importlib.util.module_from_spec(spec)
    with patch.dict(sys.modules, {"gi": gi, "gi.repository": gi.repository}):
        spec.loader.exec_module(module)
    return module


class WindowControlStylesheet(unittest.TestCase):
    def test_fixed_colours_are_the_ones_the_ndl_apps_draw(self):
        css = STYLESHEET.read_text()
        dark = (NDL / "nodalia-dark.css").read_text()
        for token in ("component-window-close", "palette-neutral-0"):
            value = re.search(rf"--ndl-{token}: (#[0-9a-fA-F]+);", dark + (NDL / "nodalia-light.css").read_text())
            self.assertIn(f"var(--ndl-{token}, {value[1].lower()})", css, token)

    def test_every_value_an_ndl_app_themes_comes_from_its_own_variable_first(self):
        ndl = (NDL / "nodalia-gtk.css").read_text()
        for name in set(re.findall(r"var\((--ndl-[a-z0-9-]+)", STYLESHEET.read_text())):
            self.assertTrue(f"var({name})" in ndl or f"var({name}," in ndl, name)

    def test_the_glyphs_exist_and_are_filled_shapes_the_shell_can_recolour(self):
        css = STYLESHEET.read_text()
        for role in ROLES:
            name = f"nodalix-window-{role}-symbolic"
            self.assertIn(f'-gtk-recolor(url("file:///usr/share/icons/hicolor/scalable/actions/{name}.svg"))', css)
            root = ElementTree.parse(CONTROLS / f"{name}.svg").getroot()
            for shape in root:
                self.assertTrue(shape.get("fill"), name)
                self.assertIsNone(shape.get("stroke"), name)

    def test_the_package_installs_what_the_migration_and_the_shell_use(self):
        package = (ROOT / "packaging/nodalix-gnome/PKGBUILD").read_text()
        self.assertIn('"$pkgdir/usr/share/nodalix/window-controls.css"', package)
        self.assertIn("usr/share/icons/hicolor/scalable/actions/nodalix-window-$role-symbolic.svg", package)
        self.assertEqual(str(preferences().WINDOW_CONTROLS_CSS), "/usr/share/nodalix/window-controls.css")


class WindowControlPreference(unittest.TestCase):
    def setUp(self):
        scratch = TemporaryDirectory()
        self.addCleanup(scratch.cleanup)
        self.config = Path(scratch.name) / "config"
        self.target = self.config / "gtk-4.0/gtk.css"
        self.prefer = lambda: preferences().prefer_nodalix_window_controls(self.config, STYLESHEET)

    def test_a_new_account_gets_the_import(self):
        self.assertTrue(self.prefer())
        self.assertEqual(self.target.read_text(), f'@import url("file://{STYLESHEET}");\n')
        self.assertEqual(self.target.stat().st_mode & 0o777, 0o644)

    def test_the_persons_rules_follow_the_import_and_it_is_added_once(self):
        self.target.parent.mkdir(parents=True)
        self.target.write_text("window { border-radius: 0; }\n")
        self.target.chmod(0o600)
        self.assertTrue(self.prefer())
        self.assertTrue(self.prefer())
        text = self.target.read_text()
        self.assertEqual(text.count("@import"), 1)
        self.assertTrue(text.startswith("@import"))
        self.assertTrue(text.endswith("window { border-radius: 0; }\n"))
        self.assertEqual(self.target.stat().st_mode & 0o777, 0o600)
        self.assertEqual(list(self.target.parent.iterdir()), [self.target])

    def test_a_linked_stylesheet_is_left_alone(self):
        theme = self.config / "theme.css"
        self.target.parent.mkdir(parents=True)
        theme.write_text("/* theme */\n")
        self.target.symlink_to(theme)
        self.assertTrue(self.prefer())
        self.assertEqual(theme.read_text(), "/* theme */\n")

    def test_it_waits_for_the_stylesheet_to_be_installed(self):
        done = preferences().prefer_nodalix_window_controls(self.config, self.config / "missing.css")
        self.assertFalse(done)
        self.assertFalse(self.target.exists())


if __name__ == "__main__":
    unittest.main()
