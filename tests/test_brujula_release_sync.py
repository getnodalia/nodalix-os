"""Offline tests for the independent browser-release synchronization."""
import importlib.util
import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

SCRIPT = Path(__file__).resolve().parents[1] / "tools/sync-brujula-release.py"
SPEC = importlib.util.spec_from_file_location("sync_brujula", SCRIPT)
sync = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(sync)
PIN = "a" * 40
NEW_PIN = "b" * 40


class BrujulaReleaseSyncTests(unittest.TestCase):
    def setUp(self):
        self.work = tempfile.TemporaryDirectory()
        self.addCleanup(self.work.cleanup)
        root = Path(self.work.name)
        self.pkg = root / "PKGBUILD"
        self.pkg.write_text(
            "pkgname=nodalix-brujula\npkgver=0.10.0\n_brujula_commit=" + PIN
            + "\nsource=(\"brujula::git+https://github.com/getnodalia/brujula.git#commit=$_brujula_commit\")\n",
            encoding="utf-8",
        )
        self.components = root / "components.json"
        self.components.write_text(json.dumps({"components": [
            {"id": "brujula", "package": "nodalix-brujula", "version": "0.10.0"},
            {"id": "updater", "package": "nodalix-updater", "version": "0.6.1"},
        ]}, indent=2), encoding="utf-8")

    def test_upgrade_changes_only_browser(self):
        self.assertTrue(sync.sync_files("v0.11.0", NEW_PIN, self.pkg, self.components))
        self.assertIn("pkgver=0.11.0", self.pkg.read_text())
        self.assertIn(f"_brujula_commit={NEW_PIN}", self.pkg.read_text())
        components = json.loads(self.components.read_text())["components"]
        self.assertEqual(components[0]["version"], "0.11.0")
        self.assertEqual(components[1]["version"], "0.6.1")

    def test_no_downgrade_or_duplicate_change(self):
        previous = self.pkg.read_text()
        self.assertFalse(sync.sync_files("v0.9.5", NEW_PIN, self.pkg, self.components))
        self.assertFalse(sync.sync_files("v0.10.0", NEW_PIN, self.pkg, self.components))
        self.assertEqual(self.pkg.read_text(), previous)

    def test_reject_prerelease_and_bad_commit(self):
        with self.assertRaises(ValueError):
            sync.version_key("v0.11.0-beta.1")
        with self.assertRaises(ValueError):
            sync.sync_files("v0.11.0", "main", self.pkg, self.components)

    def test_resolves_annotated_tag_to_commit(self):
        with patch.object(sync, "fetch_json", side_effect=[
            {"ref": "refs/tags/v0.11.0", "object": {"type": "tag", "sha": "c" * 40}},
            {"object": {"type": "commit", "sha": NEW_PIN}},
        ]):
            self.assertEqual(sync.release_commit("v0.11.0"), NEW_PIN)


    def test_applies_a_pin_resolved_by_an_earlier_job_without_the_network(self):
        output = Path(self.work.name) / "github-output"
        with patch.object(sync, "PKGBUILD", self.pkg), patch.object(sync, "COMPONENTS", self.components), \
                patch.object(sync, "fetch_json", side_effect=AssertionError("network")), \
                patch.dict("os.environ", {"GITHUB_OUTPUT": str(output)}):
            sync.main(["--version", "v0.11.0", "--commit", NEW_PIN])
        self.assertEqual(output.read_text(), f"version=0.11.0\ncommit={NEW_PIN}\n")

    def test_outputs_the_pin_in_the_file_when_upstream_is_older(self):
        output = Path(self.work.name) / "github-output"
        with patch.object(sync, "PKGBUILD", self.pkg), patch.object(sync, "COMPONENTS", self.components), \
                patch.object(sync, "latest_release", return_value=("v0.9.0", NEW_PIN)), \
                patch.dict("os.environ", {"GITHUB_OUTPUT": str(output)}):
            sync.main([])
        self.assertEqual(output.read_text(), f"version=0.10.0\ncommit={PIN}\n")


class RepositoryBehindTests(unittest.TestCase):
    def setUp(self):
        spec = importlib.util.spec_from_file_location("behind", SCRIPT.parent / "ci-brujula-behind.py")
        self.behind = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.behind)

    def test_only_a_newer_upstream_release_triggers_a_build(self):
        self.assertTrue(self.behind.is_behind("0.10.3", "v0.12.1"))
        self.assertTrue(self.behind.is_behind("0.9.9", "v0.10.0"))
        self.assertFalse(self.behind.is_behind("0.12.1", "v0.12.1"))
        self.assertFalse(self.behind.is_behind("0.13.0", "v0.12.1"))


if __name__ == "__main__":
    unittest.main()
