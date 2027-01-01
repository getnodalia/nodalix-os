"""Exercise the native multitasking schema through independent GSettings clients."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[1]
SCHEMA = "os.nodalix.multitasking"
DOCK = "os.nodalix.dock"
SWITCHES = {
    "auto-tiling": False,
    "overflow-workspace": True,
    "edge-transfer": True,
    "workspace-gestures": True,
    "reverse-swipe": False,
    "current-workspace-only": False,
}


class MultitaskingSettingsTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        shutil.copy(ROOT / "compositor/data/os.nodalix.dock.gschema.xml", temp.name)
        subprocess.run(["glib-compile-schemas", "--strict", temp.name], check=True)
        self.env = {
            **os.environ,
            "LC_ALL": "C",
            "GSETTINGS_SCHEMA_DIR": temp.name,
            "GSETTINGS_BACKEND": "keyfile",
            "XDG_CONFIG_HOME": temp.name,
            "XDG_DATA_HOME": temp.name,
            "XDG_DATA_DIRS": temp.name,
        }

    def settings(self, command, *args, schema=SCHEMA):
        result = subprocess.run(
            ["gsettings", command, schema, *args],
            env=self.env, check=True, text=True, capture_output=True,
        )
        return result.stdout.strip()

    def test_types_and_defaults(self):
        for key, default in SWITCHES.items():
            with self.subTest(key=key):
                self.assertEqual(self.settings("range", key), "type b")
                self.assertEqual(self.settings("get", key), str(default).lower())
        self.assertEqual(self.settings("range", "edge-delay"), "range i 260 650")
        self.assertEqual(self.settings("get", "edge-delay"), "420")

    def test_changes_persist_and_reset_without_affecting_the_dock(self):
        self.settings("set", "max-icon-size", "52", schema=DOCK)
        dock = self.settings("list-recursively", schema=DOCK).splitlines()
        changes = {key: str(not default).lower() for key, default in SWITCHES.items()}
        changes["edge-delay"] = "500"
        for key, value in changes.items():
            self.settings("set", key, value)
        for key, value in changes.items():
            with self.subTest(key=key):
                self.assertEqual(self.settings("get", key), value)
        self.assertCountEqual(self.settings("list-recursively", schema=DOCK).splitlines(), dock)
        self.settings("reset-recursively")
        for key, default in SWITCHES.items():
            with self.subTest(key=key):
                self.assertEqual(self.settings("get", key), str(default).lower())
        self.assertEqual(self.settings("get", "edge-delay"), "420")
        self.assertCountEqual(self.settings("list-recursively", schema=DOCK).splitlines(), dock)

    def test_edge_delay_accepts_both_limits_and_rejects_values_beyond_them(self):
        for valid, invalid in [("260", "259"), ("650", "651")]:
            with self.subTest(limit=valid):
                self.settings("set", "edge-delay", valid)
                self.assertEqual(self.settings("get", "edge-delay"), valid)
                with self.assertRaises(subprocess.CalledProcessError):
                    self.settings("set", "edge-delay", invalid)
                self.assertEqual(self.settings("get", "edge-delay"), valid)
