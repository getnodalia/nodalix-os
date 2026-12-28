"""Clock panel, including multiple monitors and failure paths without a live desktop."""
import subprocess
import tempfile
import unittest
from pathlib import Path

from test_nodalix_shell import MODULE, ROOT, fixture


class ClockMenuTests(unittest.TestCase):
    def test_preflight_guards_the_clock_before_any_other_change(self):
        for anchor in (MODULE.DATE_IMPORT, MODULE.DATE_WEATHER):
            with self.subTest(anchor=anchor), tempfile.TemporaryDirectory() as temp:
                root = Path(temp)
                fixture(root)
                date = root / "js/ui/dateMenu.js"
                date.write_text(date.read_text() + anchor)
                main = root / "js/ui/main.js"
                original = main.read_bytes()
                with self.assertRaisesRegex(ValueError, "dateMenu.js"):
                    MODULE.prepare(root, ROOT / "gnome/nodalix-shell")
                self.assertEqual(main.read_bytes(), original)
                self.assertFalse((root / "js/nodalix").exists())

    def test_native_clock_is_installed_with_legacy_fallback(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            fixture(root)
            MODULE.prepare(root, ROOT / "gnome/nodalix-shell")
            self.assertIn("nodalix/panel.js", (root / "js/js-resources.gresource.xml").read_text())
            date = (root / "js/ui/dateMenu.js").read_text()
            self.assertIn("clockWeather(Main.sessionMode", date)
            self.assertIn("() => new WeatherSection()", date)
            self.assertIn("this.menu.close()", date)
            self.assertEqual((root / "js/nodalix/panel.js").read_bytes(),
                             (ROOT / "gnome/nodalix-shell/panel.js").read_bytes())

    def test_clock_lifetime_and_forecast(self):
        subprocess.run(["node", str(ROOT / "tests/panel-weather.cjs")],
                       check=True, cwd=ROOT / "gnome/nodalix-shell")
