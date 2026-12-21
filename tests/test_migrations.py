from __future__ import annotations

import importlib.machinery
import importlib.util
import json
import os
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tests"))
sys.path.insert(0, str(ROOT / "updater"))


SPEC = importlib.util.spec_from_loader(
    "nodalix_updater",
    importlib.machinery.SourceFileLoader("nodalix_updater", str(ROOT / "updater/nodalix-updater")),
)
UPDATER = importlib.util.module_from_spec(SPEC)
assert SPEC.loader is not None
SPEC.loader.exec_module(UPDATER)

from migrations.registry import file_owned_by_package, remove_unowned_legacy_files, run_migrations  # noqa: E402
from migrations.to_0_2_0 import LEGACY_UNOWNED_FILES, applies_0_1_1_to_0_2_0, has_unowned_legacy_files  # noqa: E402




class LegacyMigrationTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.root = Path(self.temporary.name)
        self.owned: set[str] = set()

    def tearDown(self) -> None:
        self.temporary.cleanup()

    def owned_check(self, path: Path) -> bool:
        return str(path) in self.owned

    def migrate(self, files: tuple[str, ...]) -> dict:
        return remove_unowned_legacy_files(
            files=files,
            backup_dir=self.root / "backup",
            owned_check=self.owned_check,
        )

    def test_unowned_legacy_file_is_removed_and_backed_up(self) -> None:
        target = self.root / "etc" / "systemd" / "user" / "default.target.wants" / "nodalix-shell.service"
        target.parent.mkdir(parents=True)
        target.write_text("legacy", encoding="utf-8")
        result = self.migrate((str(target),))
        self.assertFalse(target.exists())
        self.assertEqual(len(result["removed"]), 1)
        backup = Path(result["removed"][0]["backup"])
        self.assertEqual(backup.read_text(encoding="utf-8"), "legacy")
        manifest = json.loads((self.root / "backup" / "manifest.json").read_text(encoding="utf-8"))
        self.assertEqual(manifest["id"], "0.1.1-to-0.2.0")
        log = (self.root / "backup" / "migration.log").read_text(encoding="utf-8")
        self.assertIn("removed", log)

    def test_missing_legacy_file_is_a_noop(self) -> None:
        missing = self.root / "missing-file"
        result = self.migrate((str(missing),))
        self.assertEqual(result["skipped"][0]["reason"], "missing")
        self.assertEqual(result["removed"], [])

    def test_packaged_file_is_not_removed(self) -> None:
        target = self.root / "owned"
        target.write_text("keep", encoding="utf-8")
        self.owned.add(str(target))
        result = self.migrate((str(target),))
        self.assertTrue(target.exists())
        self.assertEqual(result["skipped"][0]["reason"], "owned")
        self.assertEqual(result["removed"], [])

    def test_symlink_backup_preserves_target(self) -> None:
        real = self.root / "real-unit"
        real.write_text("unit", encoding="utf-8")
        link = self.root / "wants" / "nodalix-update-check.timer"
        link.parent.mkdir()
        os.symlink(real, link)
        result = self.migrate((str(link),))
        self.assertFalse(link.exists())
        backup = Path(result["removed"][0]["backup"])
        self.assertTrue(backup.is_symlink())
        self.assertEqual(Path(os.readlink(backup)), real)
        self.assertEqual(result["removed"][0]["target"], str(real))

    def test_migration_is_idempotent(self) -> None:
        target = self.root / "legacy"
        target.write_text("once", encoding="utf-8")
        first = self.migrate((str(target),))
        second = self.migrate((str(target),))
        self.assertEqual(len(first["removed"]), 1)
        self.assertEqual(second["skipped"][0]["reason"], "missing")
        self.assertFalse(target.exists())

    def test_a_run_interrupted_after_the_backup_can_be_repeated(self) -> None:
        real = self.root / "real-unit"
        real.write_text("unit", encoding="utf-8")
        link = self.root / "wants" / "nodalix-update-check.timer"
        link.parent.mkdir()
        os.symlink(real, link)
        first = self.migrate((str(link),))
        os.symlink(real, link)  # as if the run had stopped before removing it
        self.migrate((str(link),))
        self.assertFalse(link.is_symlink())
        self.assertEqual(real.read_text(encoding="utf-8"), "unit")
        self.assertTrue(Path(first["removed"][0]["backup"]).is_symlink())

    def test_a_repeated_run_keeps_the_record_of_earlier_backups(self) -> None:
        target = self.root / "legacy"
        target.write_text("once", encoding="utf-8")
        self.migrate((str(target),))
        self.migrate((str(target),))
        manifest = json.loads((self.root / "backup" / "manifest.json").read_text(encoding="utf-8"))
        self.assertEqual([item["path"] for item in manifest["removed"]], [str(target)])

    def test_ownership_query_does_not_depend_on_the_system_language(self) -> None:
        def pacman(command, **kwargs):
            english = kwargs.get("env", {}).get("LC_ALL") == "C"
            message = "error: No package owns /x" if english else "Fehler: Kein Paket besitzt /x"
            return type("Result", (), {"returncode": 1, "stdout": "", "stderr": message})()

        self.assertFalse(file_owned_by_package(Path("/x"), pacman=pacman))

    def test_run_migrations_twice_is_idempotent(self) -> None:
        target = self.root / "legacy"
        target.write_text("once", encoding="utf-8")
        kwargs = dict(
            current_version="0.2.0-beta.1",
            target_version="0.2.0-beta.3",
            compare_versions=UPDATER.compare_versions,
            state_dir=self.root / "state",
            owned_check=lambda path: False,
            files=(str(target),),
        )
        first = run_migrations(**kwargs)
        second = run_migrations(**kwargs)
        self.assertEqual(len(first), 1)
        self.assertEqual(len(first[0]["removed"]), 1)
        self.assertEqual(second, [])
        self.assertFalse(target.exists())

    def test_gate_uses_version_and_filesystem_state(self) -> None:
        compare = UPDATER.compare_versions
        leftover = self.root / "legacy-timer"
        leftover.write_text("unowned", encoding="utf-8")
        files = (str(leftover),)

        def none_owned(path: Path) -> bool:
            return False

        def all_owned(path: Path) -> bool:
            return True

        self.assertTrue(applies_0_1_1_to_0_2_0("0.1.1", "0.2.0-beta.3", compare, owned_check=none_owned, files=files))
        self.assertTrue(
            applies_0_1_1_to_0_2_0("0.2.0-beta.1", "0.2.0-beta.3", compare, owned_check=none_owned, files=files)
        )
        self.assertFalse(
            applies_0_1_1_to_0_2_0("0.2.0-beta.1", "0.2.0-beta.3", compare, owned_check=all_owned, files=files)
        )
        self.assertFalse(applies_0_1_1_to_0_2_0("0.1.1", "0.1.1", compare, owned_check=none_owned, files=files))
        missing = (str(self.root / "absent"),)
        self.assertFalse(
            applies_0_1_1_to_0_2_0("0.2.0-beta.1", "0.2.0-beta.3", compare, owned_check=none_owned, files=missing)
        )

    def test_run_migrations_from_0_1_1_with_residues(self) -> None:
        target = self.root / "legacy"
        target.write_text("gone", encoding="utf-8")
        results = run_migrations(
            "0.1.1",
            "0.2.0-beta.3",
            compare_versions=UPDATER.compare_versions,
            state_dir=self.root / "state",
            owned_check=lambda path: False,
            files=(str(target),),
        )
        self.assertEqual(len(results), 1)
        self.assertFalse(target.exists())
        self.assertEqual(len(results[0]["removed"]), 1)

    def test_run_migrations_from_beta1_with_residues(self) -> None:
        target = self.root / "legacy"
        target.write_text("still-unowned", encoding="utf-8")
        results = run_migrations(
            "0.2.0-beta.1",
            "0.2.0-beta.3",
            compare_versions=UPDATER.compare_versions,
            state_dir=self.root / "state",
            owned_check=lambda path: False,
            files=(str(target),),
        )
        self.assertEqual(len(results), 1)
        self.assertFalse(target.exists())

    def test_run_migrations_from_beta1_without_residues(self) -> None:
        missing = self.root / "absent"
        results = run_migrations(
            "0.2.0-beta.1",
            "0.2.0-beta.3",
            compare_versions=UPDATER.compare_versions,
            state_dir=self.root / "state",
            owned_check=lambda path: False,
            files=(str(missing),),
        )
        self.assertEqual(results, [])
        self.assertFalse(missing.exists())

    def test_run_migrations_skips_owned_files_on_beta1(self) -> None:
        target = self.root / "owned"
        target.write_text("keep", encoding="utf-8")
        results = run_migrations(
            "0.2.0-beta.1",
            "0.2.0-beta.3",
            compare_versions=UPDATER.compare_versions,
            state_dir=self.root / "state",
            owned_check=lambda path: True,
            files=(str(target),),
        )
        self.assertEqual(results, [])
        self.assertTrue(target.exists())

    def test_has_unowned_legacy_files(self) -> None:
        target = self.root / "blob"
        target.write_text("x", encoding="utf-8")
        self.assertTrue(has_unowned_legacy_files(files=(str(target),), owned_check=lambda path: False))
        self.assertFalse(has_unowned_legacy_files(files=(str(target),), owned_check=lambda path: True))
        self.assertFalse(has_unowned_legacy_files(files=(str(self.root / "nope"),), owned_check=lambda path: False))

    def test_known_legacy_list_matches_upgrade_conflicts(self) -> None:
        expected = {
            "/etc/nodalix-release",
            "/etc/systemd/user/default.target.wants/nodalix-shell.service",
            "/etc/systemd/system/timers.target.wants/nodalix-update-check.timer",
            "/usr/lib/qt6/qml/Caelestia/Blobs/caelestia-blobs.qmltypes",
            "/usr/lib/qt6/qml/Caelestia/Blobs/libcaelestia-blobs.so",
            "/usr/lib/qt6/qml/Caelestia/Blobs/libcaelestia-blobsplugin.so",
            "/usr/lib/qt6/qml/Caelestia/Blobs/qmldir",
        }
        self.assertEqual(set(LEGACY_UNOWNED_FILES), expected)
        self.assertNotIn("/usr/lib/qt6/qml/Caelestia/Blobs/", LEGACY_UNOWNED_FILES)


class HistoryAndStatusTests(unittest.TestCase):
    def test_empty_history_message(self) -> None:
        self.assertEqual(UPDATER.format_history([]), "No hay actualizaciones registradas.")

    def test_empty_history_json_shape(self) -> None:
        payload = UPDATER.public_info({"history": []})
        self.assertEqual(payload, {"history": []})

    def test_status_has_stage_and_timestamp(self) -> None:
        with tempfile.TemporaryDirectory() as raw:
            original = UPDATER.STATUS_PATH
            UPDATER.STATUS_PATH = Path(raw) / "status.json"
            try:
                status = UPDATER.set_status(
                    "migrating",
                    stage="migrating",
                    current_version="0.1.1",
                    target_version="0.2.0-beta.2",
                    last_error=None,
                )
            finally:
                UPDATER.STATUS_PATH = original
        self.assertEqual(status["stage"], "migrating")
        self.assertEqual(status["current_version"], "0.1.1")
        self.assertEqual(status["target_version"], "0.2.0-beta.2")
        self.assertIn("timestamp", status)
        self.assertIsNone(status["last_error"])


if __name__ == "__main__":
    unittest.main()
