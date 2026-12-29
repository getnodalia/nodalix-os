import configparser
import re
import shutil
import subprocess
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
APPS = ROOT / "apps"
APP = APPS / "monitor"
SETTINGS = APPS / "ajustes"
FILES = APPS / "archivador"


class MonitorAppTests(unittest.TestCase):
    def test_the_nodalia_libraries_are_pinned_to_exact_commits(self):
        manifest = (APPS / "Cargo.toml").read_text()
        for name in ("nodalia-theme", "egui", "eframe"):
            with self.subTest(name=name):
                self.assertRegex(
                    manifest,
                    rf'(?m)^{name}\s*=\s*\{{[^}}]*rev\s*=\s*"[0-9a-f]{{40}}"',
                    f"{name} must be a git dependency with a full commit rev",
                )
        for crate in (APP / "crates/monitor", SETTINGS / "crates/ajustes"):
            with self.subTest(crate=crate.name):
                self.assertIn("nodalix-nui.workspace = true", (crate / "Cargo.toml").read_text())

    def test_archivador_is_built_with_nodalia_ui(self):
        manifest = (FILES / "crates/archivador/Cargo.toml").read_text()
        self.assertIn("nodalix-nui", manifest)
        self.assertNotRegex(manifest, r"(?m)^(gtk4?|nodalia-gtk|nodalix-ui)\b")

    def test_the_lock_file_is_committed_and_pins_the_same_commit(self):
        manifest = (APPS / "Cargo.toml").read_text()
        rev = re.search(r'rev\s*=\s*"([0-9a-f]{40})"', manifest).group(1)
        self.assertIn(rev, (APPS / "Cargo.lock").read_text())

    def test_no_app_depends_on_gtk(self):
        for manifest in APPS.rglob("Cargo.toml"):
            if "target" in manifest.parts:
                continue
            with self.subTest(manifest=str(manifest.relative_to(APPS))):
                self.assertNotRegex(manifest.read_text(), r"(?m)^(gtk4?|nodalia-gtk|nodalix-ui)\b")

    def test_the_nodalia_ui_apps_take_their_colours_from_the_theme(self):
        # They have no style sheet: a colour of their own would be built in the code.
        for src in (APP / "crates/monitor/src", SETTINGS / "crates/ajustes/src",
                    FILES / "crates/archivador/src"):
            for path in src.rglob("*.rs"):
                with self.subTest(path=path.name):
                    self.assertNotRegex(path.read_text(), r"Color32::from_")

    def test_the_shared_theme_uses_the_system_font(self):
        theme = (APPS / "crates/nodalix-nui/src/theme.rs").read_text()
        self.assertIn('"/usr/share/fonts/nodalia"', theme)
        self.assertIn('"NodaliaArco-Regular.ttf"', theme)
        self.assertIn('"/usr/share/fonts/Adwaita"', theme)
        self.assertIn('"AdwaitaSans-Regular.ttf"', theme)

    def test_desktop_entry(self):
        entry = configparser.ConfigParser(interpolation=None)
        entry.optionxform = str
        entry.read(APP / "data/os.nodalix.Monitor.desktop")
        section = entry["Desktop Entry"]
        self.assertEqual(section["Exec"], "nodalix-monitor")
        self.assertEqual(section["StartupWMClass"], "os.nodalix.Monitor")
        self.assertIn("Name[es]", section)
        self.assertIn("System", section["Categories"])
        self.assertIn("os.nodalix.Monitor", (APP / "crates/monitor/src/main.rs").read_text())

    def test_every_source_string_has_a_spanish_translation(self):
        # What more than one app says ("About", "Cancel") is translated once, for all of them.
        common = (APPS / "crates/nodalix-base/src/i18n.rs").read_text()
        for src in (APP / "crates/monitor/src", SETTINGS / "crates/ajustes/src",
                    FILES / "crates/archivador/src"):
            catalog = (src / "i18n.rs").read_text() + common
            translated = set(re.findall(r'\(\s*"([^"]+)",\s*"[^"]*",?\s*\)', catalog))
            used = set()
            for path in src.rglob("*.rs"):
                if path.name == "i18n.rs":
                    continue
                used |= set(re.findall(r'\btr\(\s*"([^"]+)"', path.read_text()))
            self.assertTrue(used, f"no tr() calls found in {src}")
            self.assertEqual(sorted(used - translated), [], src.name)

    def test_the_settings_app_does_not_build_shell_commands(self):
        # A panel name reaches `gnome-control-center` as one argument, never through a shell.
        source = "\n".join(p.read_text() for p in (SETTINGS / "crates/ajustes/src").rglob("*.rs"))
        self.assertNotRegex(source, r'Command::new\("(sh|bash)"\)')
        self.assertNotIn(".arg(\"-c\")", source)

    @unittest.skipUnless(shutil.which("cargo"), "cargo is not installed")
    def test_core_crate_tests_pass(self):
        result = subprocess.run(
            ["cargo", "test", "-p", "monitor-core", "-p", "ajustes-core"],
            cwd=APPS,
            capture_output=True,
            text=True,
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)


if __name__ == "__main__":
    unittest.main()
