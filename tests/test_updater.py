from __future__ import annotations

import hashlib
import importlib.util
import importlib.machinery
import json
import tempfile
import unittest
from pathlib import Path
from unittest import mock
from urllib.parse import urlparse


def is_api(url: str) -> bool:
    """Whether ``url`` is a request to GitHub's REST API (by host, not by substring)."""
    return urlparse(url).hostname == "api.github.com"


ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_loader(
    "nodalix_updater",
    importlib.machinery.SourceFileLoader("nodalix_updater", str(ROOT / "updater/nodalix-updater")),
)
UPDATER = importlib.util.module_from_spec(SPEC)
assert SPEC.loader is not None
SPEC.loader.exec_module(UPDATER)


def component(component_id: str = "nodalix-release", required: bool = True, version: str = "0.2.0") -> dict:
    package = "nodalix-release" if component_id == "nodalix-release" else component_id.replace("_", "-")
    if component_id == "updater":
        package = "nodalix-updater"
    elif component_id == "shell":
        package = "nodalix-shell"
    payload = component_id.encode()
    return {
        "id": component_id,
        "name": component_id,
        "package": package,
        "version": version,
        "asset": f"{package}-{version.replace('-', '')}-1-any.pkg.tar.zst",
        "sha256": hashlib.sha256(payload).hexdigest(),
        "size": len(payload),
        "required": required,
        "restart": "shell" if component_id in {"nodalix-shell", "shell"} else "none",
    }


def manifest(components: list[dict] | None = None, version: str = "0.2.0") -> dict:
    return {
        "schema": 1,
        "schema_version": 1,
        "version": version,
        "minimum_version": "0.1.1",
        "channel": "stable",
        "arch": "x86_64",
        "shell_restart_required": False,
        "reboot_required": False,
        "components": components or [component()],
    }


def gh_release(tag: str, *, draft: bool = False, prerelease: bool = False, assets: list[str] | None = None) -> dict:
    return {
        "tag_name": tag,
        "name": tag,
        "draft": draft,
        "prerelease": prerelease,
        "published_at": "2026-09-13T00:00:00Z",
        "html_url": f"https://github.com/example/nodalix-os/releases/tag/{tag}",
        "body": "",
        "assets": [{"name": name, "browser_download_url": f"https://example.test/{name}"} for name in assets or []],
    }


class VersionTests(unittest.TestCase):
    def test_semantic_version_order(self) -> None:
        self.assertLess(UPDATER.compare_versions("0.2.0-beta.1", "0.2.0-beta.2"), 0)
        self.assertLess(UPDATER.compare_versions("0.2.0-beta.2", "0.2.0-beta.10"), 0)
        self.assertLess(UPDATER.compare_versions("0.2.0-beta.10", "0.2.0-rc.1"), 0)
        self.assertLess(UPDATER.compare_versions("0.2.0-rc.1", "0.2.0"), 0)
        self.assertLess(UPDATER.compare_versions("0.2.0", "0.2.1-beta.1"), 0)
        self.assertGreater(UPDATER.compare_versions("0.2.0", "0.2.0-rc.2"), 0)
        self.assertGreater(UPDATER.compare_versions("0.2.0-rc.10", "0.2.0-rc.2"), 0)
        self.assertLess(UPDATER.compare_versions("0.1.1", "0.2.0"), 0)
        self.assertEqual(UPDATER.compare_versions("v0.2.0", "0.2.0"), 0)
        self.assertEqual(UPDATER.compare_versions("v0.2.0-beta.1", "0.2.0-beta.1"), 0)

    def test_rejects_non_semver(self) -> None:
        with self.assertRaises(UPDATER.ManifestError):
            UPDATER.parse_version("0.2")
        with self.assertRaises(UPDATER.ManifestError):
            UPDATER.parse_version("0.2.0-beta.01")


class ChannelSelectionTests(unittest.TestCase):
    def setUp(self) -> None:
        self.releases = [
            gh_release("0.1.1"),
            gh_release("0.2.0-beta.1", prerelease=True),
            gh_release("0.2.0-beta.2", prerelease=True),
            gh_release("0.2.0-beta.10", prerelease=True),
            gh_release("0.2.0-rc.1", prerelease=True),
            gh_release("0.2.0"),
            gh_release("0.2.1-beta.1", prerelease=True),
            gh_release("9.9.9", draft=True),
            gh_release("draft-beta", draft=True, prerelease=True),
        ]

    def selected(self, channel: str, releases: list[dict] | None = None) -> str | None:
        release = UPDATER.select_release(releases or self.releases, channel)
        return None if release is None else release["tag_name"]

    def test_stable_ignores_beta_and_rc(self) -> None:
        self.assertEqual(self.selected("stable"), "0.2.0")
        self.assertNotIn(
            self.selected("stable", [gh_release("0.2.0-beta.1", prerelease=True), gh_release("0.2.0-rc.1", prerelease=True)]),
            {"0.2.0-beta.1", "0.2.0-rc.1"},
        )

    def test_stable_selects_newest_stable(self) -> None:
        releases = [gh_release("0.2.0"), gh_release("0.2.1"), gh_release("0.3.0"), gh_release("0.2.1-beta.1", prerelease=True)]
        self.assertEqual(self.selected("stable", releases), "0.3.0")

    def test_stable_ignores_github_false_prerelease_when_semver_is_pre(self) -> None:
        releases = [gh_release("0.2.0-beta.1", prerelease=False), gh_release("0.1.1")]
        self.assertEqual(self.selected("stable", releases), "0.1.1")

    def test_beta_accepts_beta_rc_and_stable(self) -> None:
        self.assertEqual(self.selected("beta", [gh_release("0.2.0-beta.1", prerelease=True)]), "0.2.0-beta.1")
        self.assertEqual(self.selected("beta", [gh_release("0.2.0-rc.1", prerelease=True)]), "0.2.0-rc.1")
        self.assertEqual(self.selected("beta", [gh_release("0.2.0")]), "0.2.0")

    def test_beta_prefers_stable_over_rc_of_same_version(self) -> None:
        releases = [gh_release("0.2.0-rc.1", prerelease=True), gh_release("0.2.0")]
        self.assertEqual(self.selected("beta", releases), "0.2.0")

    def test_beta_prefers_beta_10_over_beta_2(self) -> None:
        releases = [gh_release("0.2.0-beta.2", prerelease=True), gh_release("0.2.0-beta.10", prerelease=True)]
        self.assertEqual(self.selected("beta", releases), "0.2.0-beta.10")

    def test_beta_prefers_newer_minor_prerelease(self) -> None:
        releases = [gh_release("0.2.0"), gh_release("0.2.1-beta.1", prerelease=True)]
        self.assertEqual(self.selected("beta", releases), "0.2.1-beta.1")

    def test_drafts_are_always_ignored(self) -> None:
        releases = [gh_release("1.0.0", draft=True), gh_release("0.2.0-beta.99", draft=True, prerelease=True), gh_release("0.1.1")]
        self.assertEqual(self.selected("stable", releases), "0.1.1")
        self.assertEqual(self.selected("beta", releases), "0.1.1")

    def test_beta_does_not_use_github_list_order(self) -> None:
        releases = [
            gh_release("0.2.0-beta.2", prerelease=True),
            gh_release("0.2.0-beta.10", prerelease=True),
            gh_release("0.2.0-beta.1", prerelease=True),
        ]
        self.assertEqual(self.selected("beta", releases), "0.2.0-beta.10")

    def test_v_prefix_is_normalized(self) -> None:
        releases = [gh_release("v0.2.0-beta.1", prerelease=True), gh_release("v0.2.0")]
        self.assertEqual(self.selected("stable", releases), "v0.2.0")
        self.assertEqual(self.selected("beta", releases), "v0.2.0")

    def test_rc_alias_maps_to_beta(self) -> None:
        self.assertEqual(UPDATER.normalize_channel("rc"), "beta")
        self.assertEqual(self.selected("rc"), "0.2.1-beta.1")

    def test_legacy_stable_config_keeps_prerelease_on_beta_channel(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            config_path = Path(directory) / "updater.json"
            config_path.write_text(json.dumps({
                "repository": "owner/repo",
                "channel": "stable",
                "manifest_asset": "nodalix-manifest.json",
            }))
            with (
                mock.patch.object(UPDATER, "CONFIG_PATH", config_path),
                mock.patch.object(UPDATER, "current_version", return_value="0.2.0-beta.3"),
            ):
                self.assertEqual(UPDATER.load_config()["channel"], "beta")

    def test_explicit_stable_channel_is_respected_on_prerelease(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            config_path = Path(directory) / "updater.json"
            config_path.write_text(json.dumps({
                "repository": "owner/repo",
                "channel": "stable",
                "channel_explicit": True,
                "manifest_asset": "nodalix-manifest.json",
            }))
            with (
                mock.patch.object(UPDATER, "CONFIG_PATH", config_path),
                mock.patch.object(UPDATER, "current_version", return_value="0.2.0-beta.3"),
            ):
                self.assertEqual(UPDATER.load_config()["channel"], "stable")

    def test_config_naming_the_old_repository_follows_the_move_to_getnodalia(self) -> None:
        for old in ("danielmigueltejedor/nodalix-os", "DanielMiguelTejedor/Nodalix-OS"):
            with self.subTest(old=old), tempfile.TemporaryDirectory() as directory:
                config_path = Path(directory) / "updater.json"
                config_path.write_text(json.dumps({"repository": old, "channel": "stable"}))
                with (
                    mock.patch.object(UPDATER, "CONFIG_PATH", config_path),
                    mock.patch.object(UPDATER, "current_version", return_value="0.6.0"),
                ):
                    self.assertEqual(UPDATER.load_config()["repository"], "getnodalia/nodalix-os")

    def test_other_repositories_are_left_alone(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            config_path = Path(directory) / "updater.json"
            config_path.write_text(json.dumps({"repository": "owner/repo"}))
            with (
                mock.patch.object(UPDATER, "CONFIG_PATH", config_path),
                mock.patch.object(UPDATER, "current_version", return_value="0.6.0"),
            ):
                self.assertEqual(UPDATER.load_config()["repository"], "owner/repo")

    def test_default_repository_is_the_organisation_one(self) -> None:
        self.assertEqual(UPDATER.DEFAULT_CONFIG["repository"], "getnodalia/nodalix-os")

    def test_private_repo_downloads_use_api_asset_url(self) -> None:
        asset = {
            "url": "https://api.github.com/repos/owner/repo/releases/assets/1",
            "browser_download_url": "https://github.com/owner/repo/releases/download/0.2.0-beta.1/nodalix-manifest.json",
        }
        with mock.patch.dict(UPDATER.os.environ, {"GITHUB_TOKEN": "token"}):
            self.assertEqual(UPDATER.asset_download_url(asset), asset["url"])
        with mock.patch.dict(UPDATER.os.environ, {}, clear=False):
            UPDATER.os.environ.pop("GITHUB_TOKEN", None)
            self.assertEqual(UPDATER.asset_download_url(asset), asset["browser_download_url"])


class ManifestValidationTests(unittest.TestCase):
    def test_accepts_release_manifest(self) -> None:
        UPDATER.validate_manifest(manifest())

    def test_remote_nodalix_kernel_requires_a_signature(self) -> None:
        value = manifest([component(), component("linux-nodalix", version="7.3.1")])
        release = gh_release("0.2.0", assets=["nodalix-manifest.json"])
        config = {"manifest_asset": "nodalix-manifest.json", "require_signature": False}
        with mock.patch.object(UPDATER, "request", return_value=(json.dumps(value).encode(), {})):
            with self.assertRaisesRegex(UPDATER.IntegrityError, "not signed"):
                UPDATER.manifest_for(release, config)

    def test_installed_release_key_makes_every_remote_manifest_require_a_signature(self) -> None:
        # An unsigned manifest without a kernel component must not slip through.
        value = manifest()
        release = gh_release("0.2.0", assets=["nodalix-manifest.json"])
        config = {"manifest_asset": "nodalix-manifest.json", "require_signature": False}
        with tempfile.TemporaryDirectory() as directory:
            key = Path(directory) / "release.pub"
            key.write_text("untrusted comment: test\nRWQ=\n")
            with mock.patch.object(UPDATER, "PUBLIC_KEY_PATH", key), \
                 mock.patch.object(UPDATER, "request", return_value=(json.dumps(value).encode(), {})):
                with self.assertRaisesRegex(UPDATER.IntegrityError, "not signed"):
                    UPDATER.manifest_for(release, config)

    def test_without_a_release_key_unsigned_manifests_keep_working(self) -> None:
        value = manifest()
        release = gh_release("0.2.0", assets=["nodalix-manifest.json"])
        config = {"manifest_asset": "nodalix-manifest.json", "require_signature": False}
        with tempfile.TemporaryDirectory() as directory, \
             mock.patch.object(UPDATER, "PUBLIC_KEY_PATH", Path(directory) / "missing.pub"), \
             mock.patch.object(UPDATER, "request", return_value=(json.dumps(value).encode(), {})):
            self.assertEqual(UPDATER.manifest_for(release, config), value)

    def test_explicit_local_kernel_candidate_retains_offline_mode(self) -> None:
        value = manifest([component(), component("linux-nodalix", version="7.3.1")])
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "nodalix-manifest.json").write_text(json.dumps(value))
            info = UPDATER.candidate_info(root, {"require_signature": False})
        self.assertEqual(info["_manifest"], value)

    def test_rejects_path_traversal_asset(self) -> None:
        value = manifest()
        value["components"][0]["asset"] = "../package.pkg.tar.zst"
        with self.assertRaisesRegex(UPDATER.ManifestError, "asset name"):
            UPDATER.validate_manifest(value)

    def test_rejects_bad_checksum(self) -> None:
        value = manifest()
        value["components"][0]["sha256"] = "bad"
        with self.assertRaisesRegex(UPDATER.ManifestError, "SHA-256"):
            UPDATER.validate_manifest(value)

    def test_rejects_wrong_schema(self) -> None:
        value = manifest()
        value["schema"] = 2
        with self.assertRaisesRegex(UPDATER.ManifestError, "Schema no soportado"):
            UPDATER.validate_manifest(value)

    def test_rejects_tag_mismatch_in_release_info(self) -> None:
        release = gh_release("0.2.0-beta.1", prerelease=True, assets=["nodalix-manifest.json"])
        value = manifest(version="0.2.0-beta.2")
        with (
            mock.patch.object(UPDATER, "current_version", return_value="0.1.1"),
            mock.patch.object(UPDATER, "list_releases", return_value=[release]),
            mock.patch.object(UPDATER, "manifest_for", return_value=value),
            mock.patch.object(UPDATER, "package_installed", return_value=True),
        ):
            info = UPDATER.release_info({"repository": "owner/repo", "channel": "beta", "manifest_asset": "nodalix-manifest.json"})
        self.assertEqual(info["status"], "invalid_manifest")
        self.assertIn("no coinciden", info["error"])

    def test_optional_component_follows_installed_state(self) -> None:
        optional = component("nodalix-vinilo", required=False)
        value = manifest([component(), optional])
        with mock.patch.object(UPDATER, "package_installed", side_effect=lambda name: name == "nodalix-vinilo"):
            self.assertEqual([item["id"] for item in UPDATER.selected_components(value)], ["nodalix-release", "nodalix-vinilo"])
        with mock.patch.object(UPDATER, "package_installed", return_value=False):
            self.assertEqual([item["id"] for item in UPDATER.selected_components(value)], ["nodalix-release"])

    def test_missing_manifest_status(self) -> None:
        release = gh_release("0.2.0-beta.1", prerelease=True, assets=[])
        with (
            mock.patch.object(UPDATER, "current_version", return_value="0.1.1"),
            mock.patch.object(UPDATER, "list_releases", return_value=[release]),
        ):
            info = UPDATER.release_info({"repository": "owner/repo", "channel": "beta", "manifest_asset": "nodalix-manifest.json"})
        self.assertEqual(info["status"], "manifest_missing")
        self.assertEqual(info["candidate_version"], "0.2.0-beta.1")
        self.assertFalse(info["update_available"])
        self.assertIn("nodalix-manifest.json", info["error"])

    def test_invalid_json_manifest_status(self) -> None:
        release = gh_release("0.2.0-beta.1", prerelease=True, assets=["nodalix-manifest.json"])
        with (
            mock.patch.object(UPDATER, "current_version", return_value="0.1.1"),
            mock.patch.object(UPDATER, "list_releases", return_value=[release]),
            mock.patch.object(UPDATER, "request", return_value=(b"{not json", {})),
        ):
            info = UPDATER.release_info({"repository": "owner/repo", "channel": "beta", "manifest_asset": "nodalix-manifest.json"})
        self.assertEqual(info["status"], "invalid_manifest")

    def test_stable_channel_has_no_compatible_beta_release(self) -> None:
        releases = [gh_release("0.2.0-beta.1", prerelease=True)]
        with (
            mock.patch.object(UPDATER, "current_version", return_value="0.1.1"),
            mock.patch.object(UPDATER, "list_releases", return_value=releases),
        ):
            info = UPDATER.release_info({"repository": "owner/repo", "channel": "stable", "manifest_asset": "nodalix-manifest.json"})
        self.assertEqual(info["status"], "no_compatible_release")
        self.assertFalse(info["update_available"])


class UpdateTransactionTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.root = Path(self.temporary.name)
        self.original_paths = (
            UPDATER.RELEASE_PATH,
            UPDATER.STATE_DIR,
            UPDATER.CACHE_DIR,
            UPDATER.HISTORY_PATH,
            UPDATER.STATUS_PATH,
            UPDATER.LOCK_PATH,
            UPDATER.PACMAN_LOCK_PATH,
        )
        UPDATER.RELEASE_PATH = self.root / "nodalix-release"
        UPDATER.STATE_DIR = self.root / "state"
        UPDATER.CACHE_DIR = self.root / "cache"
        UPDATER.HISTORY_PATH = UPDATER.STATE_DIR / "history.jsonl"
        UPDATER.STATUS_PATH = UPDATER.STATE_DIR / "status.json"
        UPDATER.LOCK_PATH = UPDATER.STATE_DIR / "update.lock"
        UPDATER.PACMAN_LOCK_PATH = self.root / "pacman-db.lck"
        UPDATER.RELEASE_PATH.write_text('VERSION_ID="0.1.1"\n', encoding="utf-8")
        # Transaction tests exercise downloading, verification and pacman as
        # isolated units. Migration behavior has its own fixture-backed suite
        # and must never inspect the host running the tests.
        self.migrations = mock.patch.object(UPDATER, "run_migrations", return_value=[])
        self.migrations.start()

        # Preflight behavior has dedicated tests. Transaction tests isolate
        # downloading, pacman execution, rollback and history semantics.
        self.preflight = mock.patch.object(
            UPDATER,
            "run_package_preflight",
            return_value=[],
        )
        self.preflight.start()

    def tearDown(self) -> None:
        self.preflight.stop()
        self.migrations.stop()
        (
            UPDATER.RELEASE_PATH,
            UPDATER.STATE_DIR,
            UPDATER.CACHE_DIR,
            UPDATER.HISTORY_PATH,
            UPDATER.STATUS_PATH,
            UPDATER.LOCK_PATH,
            UPDATER.PACMAN_LOCK_PATH,
        ) = self.original_paths
        self.temporary.cleanup()
    def info(self, value: dict) -> dict:
        assets = [
            {"name": item["asset"], "browser_download_url": f"fixture://{item['id']}"}
            for item in value["components"]
        ]
        return {
            "status": "update_available",
            "update_available": True,
            "channel": "beta",
            "_manifest": value,
            "_release": {"assets": assets, "tag_name": value["version"]},
        }

    def download(self, url: str, destination: Path) -> None:
        destination.write_bytes(url.removeprefix("fixture://").encode())

    def run_command(self, command: list[str], **kwargs: object) -> mock.Mock:
        if command[:2] == ["pacman", "-Qo"]:
            return mock.Mock(returncode=1, stdout="", stderr="")
        if command[:1] == ["systemctl"]:
            return mock.Mock(returncode=0)
        self.assertEqual(command[:4], ["pacman", "-U", "--noconfirm", "--needed"])
        self.assertNotIn("--overwrite", command)
        self.assertEqual(len([item for item in command if item.endswith(".pkg.tar.zst") or "nodalix-" in Path(item).name]), 3)
        UPDATER.RELEASE_PATH.write_text('VERSION_ID="0.2.0"\n', encoding="utf-8")
        return mock.Mock(returncode=0)

    def test_installs_all_packages_in_one_pacman_transaction(self) -> None:
        value = manifest([component(), component("updater"), component("shell")])

        with (
            mock.patch.object(UPDATER.os, "geteuid", return_value=0),
            mock.patch.object(UPDATER, "release_info", return_value=self.info(value)),
            mock.patch.object(UPDATER, "package_installed", return_value=True),
            mock.patch.object(UPDATER, "download_to", side_effect=self.download),
            mock.patch.object(UPDATER.subprocess, "run", side_effect=self.run_command) as run,
        ):
            result = UPDATER.do_update({})

        pacman_u = [call for call in run.call_args_list if call.args[0][:2] == ["pacman", "-U"]]
        self.assertEqual(len(pacman_u), 1)
        self.assertEqual(result["state"], "completed")
        self.assertEqual(result["stage"], "completed")
        self.assertTrue(result["shell_restart_required"])
        self.assertEqual(json.loads(UPDATER.STATUS_PATH.read_text())["state"], "completed")
        self.assertEqual(len(UPDATER.HISTORY_PATH.read_text().splitlines()), 1)

    def test_self_update_replaces_updater_in_same_transaction(self) -> None:
        value = manifest([component(), component("updater")])
        seen: list[list[str]] = []

        def run(command: list[str], **kwargs: object) -> mock.Mock:
            if command[:2] == ["pacman", "-Qo"] or command[:1] == ["systemctl"]:
                return mock.Mock(returncode=1 if command[:2] == ["pacman", "-Qo"] else 0)
            seen.append(command)
            UPDATER.RELEASE_PATH.write_text('VERSION_ID="0.2.0"\n', encoding="utf-8")
            return mock.Mock(returncode=0)

        with (
            mock.patch.object(UPDATER.os, "geteuid", return_value=0),
            mock.patch.object(UPDATER, "release_info", return_value=self.info(value)),
            mock.patch.object(UPDATER, "package_installed", return_value=True),
            mock.patch.object(UPDATER, "download_to", side_effect=self.download),
            mock.patch.object(UPDATER.subprocess, "run", side_effect=run),
        ):
            UPDATER.do_update({})

        self.assertEqual(len(seen), 1)
        self.assertNotIn("--overwrite", seen[0])
        joined = " ".join(seen[0])
        self.assertIn("nodalix-updater-", joined)
        self.assertIn("nodalix-release-", joined)

    def test_checksum_failure_prevents_pacman_and_version_change(self) -> None:
        value = manifest()

        def corrupt(url: str, destination: Path) -> None:
            destination.write_bytes(b"corrupt")

        with (
            mock.patch.object(UPDATER.os, "geteuid", return_value=0),
            mock.patch.object(UPDATER, "release_info", return_value=self.info(value)),
            mock.patch.object(UPDATER, "package_installed", return_value=True),
            mock.patch.object(UPDATER, "download_to", side_effect=corrupt),
            mock.patch.object(UPDATER.subprocess, "run") as run,
        ):
            with self.assertRaises(UPDATER.IntegrityError):
                UPDATER.do_update({})
        run.assert_not_called()
        self.assertEqual(UPDATER.current_version(), "0.1.1")
        self.assertFalse(UPDATER.HISTORY_PATH.exists())

    def test_missing_component_asset_prevents_install(self) -> None:
        value = manifest()
        payload = self.info(value)
        payload["_release"]["assets"] = []
        with (
            mock.patch.object(UPDATER.os, "geteuid", return_value=0),
            mock.patch.object(UPDATER, "release_info", return_value=payload),
            mock.patch.object(UPDATER, "package_installed", return_value=True),
            mock.patch.object(UPDATER.subprocess, "run") as run,
        ):
            with self.assertRaises(UPDATER.ManifestMissingError):
                UPDATER.do_update({})
        run.assert_not_called()
        self.assertEqual(UPDATER.current_version(), "0.1.1")

    def test_pacman_failure_does_not_record_history(self) -> None:
        value = manifest()

        def run(command: list[str], **kwargs: object) -> mock.Mock:
            if command[:2] == ["pacman", "-Qo"]:
                return mock.Mock(returncode=1, stdout="", stderr="")
            if command[:1] == ["systemctl"]:
                return mock.Mock(returncode=0)
            return mock.Mock(returncode=1, stdout='error: failed to commit transaction (conflicting files)\nnodalix-cursor-theme: /usr/share/icons/Nodalix/index.theme exists in filesystem\n')

        with (
            mock.patch.object(UPDATER.os, "geteuid", return_value=0),
            mock.patch.object(UPDATER, "release_info", return_value=self.info(value)),
            mock.patch.object(UPDATER, "package_installed", return_value=True),
            mock.patch.object(UPDATER, "download_to", side_effect=self.download),
            mock.patch.object(UPDATER.subprocess, "run", side_effect=run),
        ):
            with self.assertRaises(UPDATER.PackageTransactionError) as ctx:
                UPDATER.do_update({})

        self.assertIn("conflicting files", str(ctx.exception))
        self.assertIn("exists in filesystem", str(ctx.exception))
        self.assertEqual(UPDATER.current_version(), "0.1.1")
        self.assertFalse(UPDATER.HISTORY_PATH.exists())
        self.assertTrue(UPDATER.pacman_log_path().exists())

    def test_preflight_failure_prevents_pacman_transaction(self) -> None:
        value = manifest()

        error = UPDATER.PackagePreflightError(
            "conflicting files",
            target_version="0.2.0",
            conflicts=[
                {
                    "package": "nodalix-cursor-theme",
                    "path": "/usr/share/icons/Nodalix/index.theme",
                    "kind": "unowned",
                    "owner": None,
                }
            ],
        )

        with (
            mock.patch.object(
                UPDATER.os,
                "geteuid",
                return_value=0,
            ),
            mock.patch.object(
                UPDATER,
                "release_info",
                return_value=self.info(value),
            ),
            mock.patch.object(
                UPDATER,
                "package_installed",
                return_value=True,
            ),
            mock.patch.object(
                UPDATER,
                "download_to",
                side_effect=self.download,
            ),
            mock.patch.object(
                UPDATER,
                "run_package_preflight",
                side_effect=error,
            ),
            mock.patch.object(
                UPDATER,
                "run_pacman_transaction",
            ) as transaction,
        ):
            with self.assertRaises(
                UPDATER.PackagePreflightError
            ):
                UPDATER.do_update({})

        transaction.assert_not_called()

        self.assertEqual(
            UPDATER.current_version(),
            "0.1.1",
        )

        self.assertFalse(
            UPDATER.HISTORY_PATH.exists()
        )

    def test_pacman_is_not_called_with_overwrite(self) -> None:
        value = manifest()
        seen: list[list[str]] = []

        def run(command: list[str], **kwargs: object) -> mock.Mock:
            seen.append(command)
            if command[:2] == ["pacman", "-Qo"]:
                return mock.Mock(returncode=1)
            if command[:1] == ["systemctl"]:
                return mock.Mock(returncode=0)
            UPDATER.RELEASE_PATH.write_text('VERSION_ID="0.2.0"\n', encoding="utf-8")
            return mock.Mock(returncode=0)

        with (
            mock.patch.object(UPDATER.os, "geteuid", return_value=0),
            mock.patch.object(UPDATER, "release_info", return_value=self.info(value)),
            mock.patch.object(UPDATER, "package_installed", return_value=True),
            mock.patch.object(UPDATER, "download_to", side_effect=self.download),
            mock.patch.object(UPDATER.subprocess, "run", side_effect=run),
        ):
            UPDATER.do_update({})
        self.assertTrue(any(cmd[:2] == ["pacman", "-U"] for cmd in seen))
        self.assertFalse(any("--overwrite" in cmd for cmd in seen))

    def test_a_locked_package_database_stops_before_any_download(self) -> None:
        value = manifest()
        with tempfile.TemporaryDirectory() as scratch:
            lock = Path(scratch) / "db.lck"
            lock.touch()
            with (
                mock.patch.object(UPDATER, "PACMAN_LOCK_PATH", lock),
                mock.patch.object(UPDATER.os, "geteuid", return_value=0),
                mock.patch.object(UPDATER, "release_info", return_value=self.info(value)),
                mock.patch.object(UPDATER, "package_installed", return_value=True),
                mock.patch.object(UPDATER, "download_to") as download,
                mock.patch.object(UPDATER, "run_migrations") as migrations,
            ):
                with self.assertRaises(UPDATER.BusyError):
                    UPDATER.do_update({})
        download.assert_not_called()
        migrations.assert_not_called()


class PacmanTransactionTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temporary = tempfile.TemporaryDirectory()
        self.root = Path(self.temporary.name)
        self.old_state = UPDATER.STATE_DIR
        self.old_lock = UPDATER.PACMAN_LOCK_PATH
        UPDATER.STATE_DIR = self.root / "state"
        UPDATER.PACMAN_LOCK_PATH = self.root / "db.lck"

    def tearDown(self) -> None:
        UPDATER.STATE_DIR = self.old_state
        UPDATER.PACMAN_LOCK_PATH = self.old_lock
        self.temporary.cleanup()

    def _prepare_desktop(self, browser_dependency, *, browser_in_candidate=False,
                         installed_result=0, sync_result=0):
        rows = [
            {"pkgname": ["nodalix-gnome"], "depend": ["mutter"]},
            {"pkgname": ["nodalix-release"], "depend": [browser_dependency, "mutter"]},
        ]
        if browser_in_candidate:
            rows.append({"pkgname": ["nodalix-brujula"], "depend": ["webkitgtk-6.0"]})
        archives = [str(i) for i in range(len(rows))]
        calls = []

        def run(argv, **kwargs):
            calls.append(argv)
            if argv[:2] == ["pacman", "-T"]:
                return mock.Mock(returncode=installed_result)
            self.assertEqual(argv[:2], ["pacman", "-Syu"])
            return mock.Mock(returncode=sync_result, stdout="dependency log")

        with mock.patch.object(UPDATER, "package_metadata", side_effect=rows), \
                mock.patch.object(UPDATER, "set_status"), \
                mock.patch.object(UPDATER, "current_version", return_value="0.8.0-beta.2"), \
                mock.patch.object(UPDATER.subprocess, "run", side_effect=run):
            UPDATER.prepare_gnome_dependencies(archives, "0.8.0-beta.3")
        return calls

    def test_independently_updated_browser_is_not_a_sync_target(self):
        calls = self._prepare_desktop("nodalix-brujula>=0.12.1")
        self.assertEqual(calls, [
            ["pacman", "-T", "--", "nodalix-brujula>=0.12.1"],
            ["pacman", "-Syu", "--needed", "--noconfirm", "--ignore", "linux-nodalix", "mutter"],
        ])
        self.assertEqual((UPDATER.STATE_DIR / "last-dependencies.log").read_text(), "dependency log")

    def test_missing_or_insufficient_browser_is_not_ignored(self):
        for result in (127, 1):
            with self.subTest(result=result):
                calls = self._prepare_desktop("nodalix-brujula>=0.13.0", installed_result=result)
                self.assertEqual(calls[0], ["pacman", "-T", "--", "nodalix-brujula>=0.13.0"])
                self.assertIn("nodalix-brujula>=0.13.0", calls[-1])

    def test_browser_in_candidate_only_requires_its_external_dependencies(self):
        calls = self._prepare_desktop("nodalix-brujula", browser_in_candidate=True)
        self.assertEqual(calls, [
            ["pacman", "-Syu", "--needed", "--noconfirm", "--ignore", "linux-nodalix",
             "mutter", "webkitgtk-6.0"],
        ])

    def test_dependency_sync_failure_remains_fatal_and_names_log(self):
        with self.assertRaises(UPDATER.PackageTransactionError) as ctx:
            self._prepare_desktop("nodalix-brujula", sync_result=1)
        log = UPDATER.STATE_DIR / "last-dependencies.log"
        self.assertIn(str(log), str(ctx.exception))
        self.assertEqual(ctx.exception.returncode, 1)
        self.assertEqual(log.read_text(), "dependency log")

    def test_pacman_failure_persists_full_output(self) -> None:
        output = 'error: failed to commit transaction (conflicting files)\nnodalix-cursor-theme: /usr/share/icons/Nodalix/index.theme exists in filesystem\n'
        result = mock.Mock(returncode=1, stdout=output)

        with mock.patch.object(
            UPDATER.subprocess,
            "run",
            return_value=result,
        ):
            with self.assertRaises(UPDATER.PackageTransactionError) as ctx:
                UPDATER.run_pacman_transaction(
                    ["/tmp/nodalix.pkg.tar.zst"],
                    target_version="0.2.3",
                )

        self.assertEqual(UPDATER.pacman_log_path().read_text(), output)
        self.assertIn("exists in filesystem", str(ctx.exception))
        self.assertEqual(ctx.exception.returncode, 1)
        self.assertEqual(ctx.exception.target_version, "0.2.3")

    def test_pacman_lock_blocks_transaction(self) -> None:
        UPDATER.PACMAN_LOCK_PATH.parent.mkdir(parents=True, exist_ok=True)
        UPDATER.PACMAN_LOCK_PATH.touch()

        with mock.patch.object(UPDATER.subprocess, "run") as run:
            with self.assertRaises(UPDATER.BusyError):
                UPDATER.run_pacman_transaction(
                    ["/tmp/nodalix.pkg.tar.zst"],
                    target_version="0.2.3",
                )

        run.assert_not_called()

    def test_successful_transaction_also_writes_log(self) -> None:
        output = 'transaction completed\n'
        result = mock.Mock(returncode=0, stdout=output)

        with mock.patch.object(
            UPDATER.subprocess,
            "run",
            return_value=result,
        ):
            UPDATER.run_pacman_transaction(
                ["/tmp/nodalix.pkg.tar.zst"],
                target_version="0.2.3",
            )

        self.assertEqual(
            UPDATER.pacman_log_path().read_text(),
            output,
        )

    def test_batched_owner_lookup_uses_one_pacman_process_for_many_files(self) -> None:
        paths = [
            Path("/usr/share/nodalix/a"),
            Path("/usr/share/nodalix/b"),
        ]

        output = (
            "/usr/share/nodalix/a is owned by nodalix-shell 0.2.4-1\n"
            "/usr/share/nodalix/b is owned by nodalix-apps 0.2.4-1\n"
        )

        with mock.patch.object(
            UPDATER.subprocess,
            "run",
            return_value=mock.Mock(
                returncode=0,
                stdout=output,
                stderr="",
            ),
        ) as run:
            owners = UPDATER.installed_path_owners(paths)

        self.assertEqual(
            owners["/usr/share/nodalix/a"],
            "nodalix-shell",
        )
        self.assertEqual(
            owners["/usr/share/nodalix/b"],
            "nodalix-apps",
        )
        self.assertEqual(run.call_count, 1)
        self.assertEqual(
            run.call_args.args[0][:3],
            ["pacman", "-Qo", "--"],
        )

    def test_preflight_detects_unowned_cursor_from_0_2_2(self) -> None:
        cursor = (
            self.root
            / "usr/share/icons/Nodalix/index.theme"
        )
        cursor.parent.mkdir(parents=True)
        cursor.write_text("legacy cursor", encoding="utf-8")

        def payload(_package: str):
            return (
                "nodalix-cursor-theme",
                [
                    "usr/share/icons/Nodalix/index.theme",
                ],
            )

        conflicts = UPDATER.package_conflicts(
            ["/tmp/nodalix-cursor-theme.pkg.tar.zst"],
            root=self.root,
            payload_reader=payload,
            owner_lookup=lambda _path: None,
        )

        self.assertEqual(len(conflicts), 1)
        self.assertEqual(
            conflicts[0]["path"],
            "/usr/share/icons/Nodalix/index.theme",
        )
        self.assertEqual(
            conflicts[0]["kind"],
            "unowned",
        )
        self.assertIsNone(conflicts[0]["owner"])

    def test_preflight_allows_file_owned_by_same_package(self) -> None:
        target = self.root / "usr/share/nodalix/file"
        target.parent.mkdir(parents=True)
        target.write_text("old", encoding="utf-8")

        conflicts = UPDATER.package_conflicts(
            ["/tmp/shell.pkg.tar.zst"],
            root=self.root,
            payload_reader=lambda _package: (
                "nodalix-shell",
                ["usr/share/nodalix/file"],
            ),
            owner_lookup=lambda _path: "nodalix-shell",
        )

        self.assertEqual(conflicts, [])

    def test_preflight_detects_file_owned_by_other_package(self) -> None:
        target = self.root / "usr/share/nodalix/file"
        target.parent.mkdir(parents=True)
        target.write_text("existing", encoding="utf-8")

        conflicts = UPDATER.package_conflicts(
            ["/tmp/shell.pkg.tar.zst"],
            root=self.root,
            payload_reader=lambda _package: (
                "nodalix-shell",
                ["usr/share/nodalix/file"],
            ),
            owner_lookup=lambda _path: "some-other-package",
        )

        self.assertEqual(len(conflicts), 1)
        self.assertEqual(
            conflicts[0]["kind"],
            "other_owner",
        )
        self.assertEqual(
            conflicts[0]["owner"],
            "some-other-package",
        )


class WebReleaseTests(unittest.TestCase):
    """The release list comes from GitHub's web pages, which have no hourly request limit."""

    REPO = "owner/repo"
    DIGEST = "cd" * 32

    @staticmethod
    def feed(*tags: str) -> bytes:
        entries = "".join(
            f'<entry><updated>2026-12-0{n + 1}T10:00:00Z</updated>'
            f'<link rel="alternate" type="text/html" href="https://github.com/owner/repo/releases/tag/{tag}"/>'
            f"<title>Nodalix {tag}</title></entry>"
            for n, tag in enumerate(tags)
        )
        return f'<?xml version="1.0"?><feed xmlns="http://www.w3.org/2005/Atom">{entries}</feed>'.encode()

    def page(self, tag: str) -> bytes:
        base = f"/owner/repo/releases/download/{tag}"
        return (
            f'<a href="{base}/nodalix-manifest.json">nodalix-manifest.json</a><span>sha256:{self.DIGEST}</span>'
            f'<a href="{base}/nodalix-manifest.json.minisig">sig</a>'
            f'<a href="/owner/repo/archive/refs/tags/{tag}.zip">src</a>'
        ).encode()

    def fake_request(self, calls: list[str], feed: bytes, pages: dict[str, bytes]):
        def fake(url: str, accept: str = "", attempts: int = 3, authorize: bool = True):
            calls.append(url)
            self.assertFalse(authorize, "a token is never sent to the web pages")
            if url.endswith("/releases.atom"):
                return feed, {}
            for tag, body in pages.items():
                if url.endswith(f"/releases/expanded_assets/{tag}"):
                    return body, {}
            if "/docs/release-notes/" in url:
                return b"## Notes\n", {}
            raise FileNotFoundError(url)

        return fake

    def test_the_chosen_release_gets_its_files_without_the_api(self) -> None:
        calls: list[str] = []
        fake = self.fake_request(calls, self.feed("v0.3.0", "v0.2.9"), {"v0.3.0": self.page("v0.3.0")})
        with mock.patch.object(UPDATER, "request", side_effect=fake):
            releases = UPDATER.list_releases(self.REPO, "stable")
        self.assertFalse([url for url in calls if is_api(url)])
        chosen = UPDATER.select_release(releases, "stable")
        self.assertEqual(chosen["tag_name"], "v0.3.0")
        assets = UPDATER.assets_by_name(chosen)
        self.assertEqual(
            assets["nodalix-manifest.json"]["browser_download_url"],
            "https://github.com/owner/repo/releases/download/v0.3.0/nodalix-manifest.json",
        )
        self.assertEqual(assets["nodalix-manifest.json"]["digest"], f"sha256:{self.DIGEST}")
        self.assertEqual(chosen["body"], "## Notes\n")
        self.assertEqual(chosen["html_url"], "https://github.com/owner/repo/releases/tag/v0.3.0")
        # The release that was not chosen is not read.
        self.assertFalse([url for url in calls if url.endswith("expanded_assets/v0.2.9")])

    def test_the_stable_channel_skips_a_pre_release(self) -> None:
        calls: list[str] = []
        pages = {"v0.3.0": self.page("v0.3.0"), "v0.4.0-beta.1": self.page("v0.4.0-beta.1")}
        fake = self.fake_request(calls, self.feed("v0.4.0-beta.1", "v0.3.0"), pages)
        with mock.patch.object(UPDATER, "request", side_effect=fake):
            stable = UPDATER.select_release(UPDATER.list_releases(self.REPO, "stable"), "stable")
            beta = UPDATER.select_release(UPDATER.list_releases(self.REPO, "beta"), "beta")
        self.assertEqual(stable["tag_name"], "v0.3.0")
        self.assertEqual(beta["tag_name"], "v0.4.0-beta.1")

    def test_a_page_that_is_not_the_release_falls_back_to_the_api(self) -> None:
        calls: list[str] = []
        fake = self.fake_request(calls, self.feed("v0.3.0"), {"v0.3.0": b"<html>sign in</html>"})
        api = [{"tag_name": "v9.9.9", "draft": False, "prerelease": False, "assets": []}]

        def routed(url: str, *args, **kwargs):
            if is_api(url):
                calls.append(url)
                return json.dumps(api).encode(), {}
            return fake(url, *args, **kwargs)

        with mock.patch.object(UPDATER, "request", side_effect=routed):
            releases = UPDATER.list_releases(self.REPO, "stable")
        self.assertEqual(releases[0]["tag_name"], "v9.9.9")
        self.assertEqual(len([url for url in calls if is_api(url)]), 1)

    def test_a_feed_that_is_not_a_feed_falls_back_to_the_api(self) -> None:
        def routed(url: str, *args, **kwargs):
            if is_api(url):
                return b"[]", {}
            return b"<html>not a feed</html>", {}

        with mock.patch.object(UPDATER, "request", side_effect=routed):
            self.assertEqual(UPDATER.list_releases(self.REPO, "stable"), [])

    def test_feed_links_that_are_not_releases_of_the_repository_are_ignored(self) -> None:
        feed = (
            '<feed xmlns="http://www.w3.org/2005/Atom">'
            '<entry><link href="https://evil.example/owner/repo/releases/tag/v1.0.0"/></entry>'
            '<entry><link href="https://github.com/other/repo/releases/tag/v1.0.0"/></entry>'
            '<entry><link href="https://github.com/owner/repo/releases/tag/v1%2F..%2Fx"/></entry>'
            '<entry><link href="https://github.com/owner/repo/releases/tag/v0.3.0"/></entry>'
            "</feed>"
        ).encode()
        with mock.patch.object(UPDATER, "request", return_value=(feed, {})):
            entries = UPDATER.web_release_entries(self.REPO)
        self.assertEqual([entry["tag_name"] for entry in entries], ["v0.3.0"])

    def test_a_bad_repository_name_is_refused(self) -> None:
        with self.assertRaises(UPDATER.NetworkError):
            UPDATER.list_releases_web("owner/repo/../x", "stable")


class DownloadTests(unittest.TestCase):
    class Response:
        def __init__(self, body: bytes, length: int) -> None:
            self.body, self.headers = body, {"Content-Length": str(length)}

        def __enter__(self):
            return self

        def __exit__(self, *exc) -> None:
            return None

        def read(self, size: int) -> bytes:
            body, self.body = self.body, b""
            return body

    def download(self, body: bytes, length: int) -> Path:
        directory = Path(tempfile.mkdtemp())
        self.addCleanup(lambda: __import__("shutil").rmtree(directory, ignore_errors=True))
        destination = directory / "pkg.pkg.tar.zst"
        opener = mock.Mock()
        opener.open.return_value = self.Response(body, length)
        with mock.patch.object(UPDATER, "github_opener", return_value=opener):
            UPDATER.download_to("https://example.invalid/pkg", destination)
        return destination

    def test_a_complete_download_is_kept(self) -> None:
        self.assertEqual(self.download(b"abcd", 4).read_bytes(), b"abcd")

    def test_a_download_cut_short_is_a_network_error_and_leaves_nothing(self) -> None:
        directory = Path(tempfile.mkdtemp())
        self.addCleanup(lambda: __import__("shutil").rmtree(directory, ignore_errors=True))
        destination = directory / "pkg.pkg.tar.zst"
        opener = mock.Mock()
        opener.open.return_value = self.Response(b"ab", 4)
        with mock.patch.object(UPDATER, "github_opener", return_value=opener):
            with self.assertRaises(UPDATER.NetworkError):
                UPDATER.download_to("https://example.invalid/pkg", destination)
        self.assertEqual(list(directory.iterdir()), [])


class PreflightTests(unittest.TestCase):
    def setUp(self) -> None:
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)

    def free(self, amount: int):
        return mock.patch.object(UPDATER.shutil, "disk_usage", return_value=mock.Mock(free=amount))

    def test_too_little_space_stops_before_downloading(self) -> None:
        with self.free(1024):
            with self.assertRaises(UPDATER.DiskSpaceError):
                UPDATER.ensure_free_space(self.root, [{"asset": "a", "size": 10}])

    def test_a_cached_download_is_not_counted_twice(self) -> None:
        (self.root / "a").write_bytes(b"x" * 10)
        with self.free(UPDATER.MINIMUM_FREE_BYTES):
            UPDATER.ensure_free_space(self.root, [{"asset": "a", "size": 10}])

    def test_a_full_disk_while_downloading_is_not_a_network_error(self) -> None:
        opener = mock.Mock()
        opener.open.side_effect = OSError(28, "No space left on device")
        with mock.patch.object(UPDATER, "github_opener", return_value=opener):
            with self.assertRaises(UPDATER.DiskSpaceError):
                UPDATER.download_to("https://example.invalid/pkg", self.root / "pkg")

    def test_a_second_updater_does_not_overwrite_the_running_status(self) -> None:
        with (
            mock.patch.object(UPDATER.sys, "argv", ["nodalix-updater", "update", "--json"]),
            mock.patch.object(UPDATER, "current_version", return_value="0.2.0"),
            mock.patch.object(UPDATER, "load_config", return_value={}),
            mock.patch.object(UPDATER, "do_update", side_effect=UPDATER.ConcurrentUpdateError("busy")),
            mock.patch.object(UPDATER, "set_status") as set_status,
            mock.patch("builtins.print"),
        ):
            self.assertEqual(UPDATER.main(), 2)
        set_status.assert_not_called()


class RecoveryPointTests(unittest.TestCase):
    def run_with(self, **result):
        return mock.patch.object(UPDATER.subprocess, "run", return_value=mock.Mock(**result))

    def test_the_reason_for_a_failed_snapshot_is_reported(self) -> None:
        with self.run_with(returncode=1, stdout='{"error": "Not enough free space"}\n', stderr=""):
            with self.assertRaisesRegex(UPDATER.RecoveryPointError, "Not enough free space"):
                UPDATER.create_recovery_point()

    def test_a_failure_without_json_is_still_explained(self) -> None:
        with self.run_with(returncode=2, stdout="", stderr="boom"):
            with self.assertRaisesRegex(UPDATER.RecoveryPointError, "boom"):
                UPDATER.create_recovery_point()


class InterruptionTests(unittest.TestCase):
    def setUp(self) -> None:
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)

    def test_status_is_flushed_to_disk_before_it_replaces_the_old_one(self) -> None:
        order: list[str] = []
        replace = UPDATER.os.replace
        with (
            mock.patch.object(UPDATER.os, "fsync", side_effect=lambda fd: order.append("fsync")),
            mock.patch.object(UPDATER.os, "replace", side_effect=lambda a, b: (order.append("replace"), replace(a, b))),
        ):
            UPDATER.atomic_json(self.root / "status.json", {"state": "idle"})
        self.assertEqual(order, ["fsync", "replace", "fsync"])

    def test_a_cut_history_line_does_not_hide_the_rest(self) -> None:
        history = self.root / "history.jsonl"
        history.write_text('{"to": "0.2.0"}\n{"to": "0.3', encoding="utf-8")
        with mock.patch.object(UPDATER, "HISTORY_PATH", history), mock.patch.object(UPDATER, "STATE_DIR", self.root):
            UPDATER.record_history("0.3.0", "0.4.0", [])
            self.assertEqual([event["to"] for event in UPDATER.read_history()], ["0.2.0", "0.4.0"])

    def test_a_dropped_connection_is_retried(self) -> None:
        with (
            mock.patch.object(UPDATER, "download_to", side_effect=[UPDATER.NetworkError("cut"), None]) as download,
            mock.patch.object(UPDATER.time, "sleep"),
        ):
            UPDATER.download_with_retries("https://example.invalid/p", self.root / "p")
        self.assertEqual(download.call_count, 2)

    def test_a_full_disk_is_not_retried(self) -> None:
        with mock.patch.object(UPDATER, "download_to", side_effect=UPDATER.DiskSpaceError("full")) as download:
            with self.assertRaises(UPDATER.DiskSpaceError):
                UPDATER.download_with_retries("https://example.invalid/p", self.root / "p")
        self.assertEqual(download.call_count, 1)


class DeprecatedCallTests(unittest.TestCase):
    """Python 3.13 deprecates passing maxsplit/count positionally to re.split/sub/subn."""

    POSITIONAL_LIMIT = {"split": 2, "sub": 3, "subn": 3}

    def test_no_positional_regex_limit_in_updater_sources(self) -> None:
        import ast
        sources = [path for path in (ROOT / "updater").rglob("*")
                   if path.is_file() and "vendor" not in path.relative_to(ROOT / "updater").parts
                   and (path.suffix == ".py" or
                        path.read_bytes().startswith(b"#!/usr/bin/env python"))]
        self.assertTrue(sources)
        offenders = []
        for path in sources:
            for node in ast.walk(ast.parse(path.read_text(), filename=str(path))):
                if (isinstance(node, ast.Call) and isinstance(node.func, ast.Attribute)
                        and isinstance(node.func.value, ast.Name) and node.func.value.id == "re"
                        and node.func.attr in self.POSITIONAL_LIMIT
                        and len(node.args) > self.POSITIONAL_LIMIT[node.func.attr]):
                    offenders.append(f"{path.name}:{node.lineno}")
        self.assertEqual(offenders, [])


if __name__ == "__main__":
    unittest.main()
