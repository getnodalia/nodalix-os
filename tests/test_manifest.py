from __future__ import annotations

import importlib.util
import json
import runpy
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch


ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("generate_manifest", ROOT / "tools/generate-manifest.py")
MODULE = importlib.util.module_from_spec(SPEC)
assert SPEC.loader is not None
SPEC.loader.exec_module(MODULE)


class ManifestTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        (self.root / "VERSION").write_text("0.2.0\n", encoding="utf-8")
        self.definition = {
            "schema_version": 1,
            "minimum_version": "0.1.1",
            "channel": "stable",
            "components": [
                {
                    "id": "nodalix-release",
                    "name": "Nodalix",
                    "package": "nodalix-release",
                    "version": "0.2.0",
                    "required": True,
                    "restart": "none",
                }
            ],
        }
        (self.root / "components.json").write_text(json.dumps(self.definition), encoding="utf-8")

    def tearDown(self) -> None:
        self.temp.cleanup()

    def test_manifest_rejects_mislabeled_release_channels(self) -> None:
        (self.root / "nodalix-release-0.2.0-1-any.pkg.tar.zst").write_bytes(b"package")
        for version, channel in [("0.2.0", "beta"), ("0.2.0-beta.1", "stable")]:
            (self.root / "VERSION").write_text(version)
            (self.root / "components.json").write_text(json.dumps(dict(self.definition, channel=channel)))
            with self.assertRaisesRegex(MODULE.ManifestError, "channel"):
                MODULE.generate(self.root / "VERSION", self.root / "components.json", self.root)

    def test_generates_checksum_and_size_from_real_asset(self) -> None:
        asset = self.root / "nodalix-release-0.2.0-1-any.pkg.tar.zst"
        asset.write_bytes(b"package")
        result = MODULE.generate(self.root / "VERSION", self.root / "components.json", self.root)
        component = result["components"][0]
        self.assertEqual(result["version"], "0.2.0")
        self.assertEqual(component["asset"], asset.name)
        self.assertEqual(component["size"], 7)
        self.assertRegex(component["sha256"], r"^[0-9a-f]{64}$")

    def test_maps_semver_prerelease_to_arch_pkgver(self) -> None:
        (self.root / "VERSION").write_text("0.2.0-beta.1\n", encoding="utf-8")
        self.definition["channel"] = "beta"
        self.definition["components"][0]["version"] = "0.2.0-beta.1"
        (self.root / "components.json").write_text(json.dumps(self.definition), encoding="utf-8")
        asset = self.root / "nodalix-release-0.2.0beta.1-1-any.pkg.tar.zst"
        asset.write_bytes(b"package")
        result = MODULE.generate(self.root / "VERSION", self.root / "components.json", self.root)
        self.assertEqual(result["version"], "0.2.0-beta.1")
        self.assertEqual(result["channel"], "beta")
        self.assertEqual(result["components"][0]["asset"], asset.name)

    def test_ignores_debug_packages(self) -> None:
        (self.root / "nodalix-release-0.2.0-1-any.pkg.tar.zst").write_bytes(b"real")
        (self.root / "nodalix-release-0.2.0-debug-1-any.pkg.tar.zst").write_bytes(b"dbg")
        result = MODULE.generate(self.root / "VERSION", self.root / "components.json", self.root)
        self.assertEqual(result["components"][0]["asset"], "nodalix-release-0.2.0-1-any.pkg.tar.zst")

    def test_rejects_missing_asset(self) -> None:
        with self.assertRaisesRegex(MODULE.ManifestError, "expected one package"):
            MODULE.generate(self.root / "VERSION", self.root / "components.json", self.root)

    def test_component_package_cannot_expand_a_glob_or_escape_the_assets_directory(self) -> None:
        for name in ("../nodalix-release", "nodalix-*", "/tmp/nodalix-release"):
            with self.subTest(name=name), self.assertRaisesRegex(MODULE.ManifestError, "invalid package"):
                MODULE.unique_package_asset(self.root, name, "0.2.0")

    def test_package_asset_must_not_be_a_symlink(self) -> None:
        name = "nodalix-release-0.2.0-1-any.pkg.tar.zst"
        (self.root / name).symlink_to(self.root / "VERSION")
        with self.assertRaisesRegex(MODULE.ManifestError, "expected one package"):
            MODULE.unique_package_asset(self.root, "nodalix-release", "0.2.0")

    def test_rejects_ambiguous_assets(self) -> None:
        for release in (1, 2):
            (self.root / f"nodalix-release-0.2.0-{release}-any.pkg.tar.zst").write_bytes(b"x")
        with self.assertRaisesRegex(MODULE.ManifestError, "expected one package"):
            MODULE.generate(self.root / "VERSION", self.root / "components.json", self.root)

    def test_rejects_duplicate_component(self) -> None:
        self.definition["components"].append(dict(self.definition["components"][0]))
        (self.root / "components.json").write_text(json.dumps(self.definition), encoding="utf-8")
        (self.root / "nodalix-release-0.2.0-1-any.pkg.tar.zst").write_bytes(b"x")
        with self.assertRaisesRegex(MODULE.ManifestError, "duplicate component"):
            MODULE.generate(self.root / "VERSION", self.root / "components.json", self.root)

    def test_candidate_reuse_validates_source_sha_before_calling_git(self) -> None:
        tool = runpy.run_path(str(ROOT / "tools/ci-reuse-artifacts.py"))
        run = {"head_repository": {"full_name": tool["REPO"]}, "head_sha": "--no-index"}
        with patch("subprocess.check_output") as command:
            with self.assertRaisesRegex(ValueError, "Invalid source commit SHA"):
                tool["verify_source"](run)
        command.assert_not_called()


if __name__ == "__main__":
    unittest.main()
