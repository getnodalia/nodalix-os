"""Compatibility with the released 0.7.0 client. No network, root or installation."""
import importlib.machinery
import importlib.util
import json
import os
import shutil
import runpy
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
# Pin the shipped code so the test cannot silently use a newer client.
CLIENT = "784975fbf7d0b20f60f049a4f8905f198a77da57"
BETA_CLIENTS = {
    "0.8.0-beta.2": "7160cc41bdd72338b808edae707ceef6d5424c90",
    "0.8.0-beta.3": "5a808d35ce81bb7a5df387d50b23f07a2fa536d0",
    "0.8.0-beta.4": "d972caed61b0114ebcf7e7c630fc8d6e7e8fa09b",
}


def load_client(directory, commit=CLIENT, version="0.7.0"):
    for name in ("nodalix-updater", "updater.json", "release.pub", "migrations/__init__.py",
                 "migrations/registry.py", "migrations/to_0_2_0.py", "migrations/to_0_5_1.py"):
        target = directory / name
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(subprocess.check_output(["git", "show", f"{commit}:updater/{name}"], cwd=ROOT))

    loader = importlib.machinery.SourceFileLoader("client_070", str(directory / "nodalix-updater"))
    client = importlib.util.module_from_spec(importlib.util.spec_from_loader(loader.name, loader))
    # Other updater tests may have already imported the current migrations.
    with patch.object(sys, "path", sys.path.copy()), patch.dict(sys.modules):
        for name in list(sys.modules):
            if name == "migrations" or name.startswith("migrations."):
                del sys.modules[name]
        loader.exec_module(client)
    client.CONFIG_PATH = directory / "updater.json"
    client.PUBLIC_KEY_PATH = directory / "release.pub"
    client.RELEASE_PATH = directory / "nodalix-release"
    client.RELEASE_PATH.write_text(f"VERSION_ID={version}\n")
    client.PACMAN_LOCK_PATH = directory / "db.lck"
    client.STATE_DIR = directory / "state"
    return client


class UpgradeFrom070Tests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.directory = Path(temp.name)
        self.client = load_client(self.directory)

    def test_beta_requires_explicit_opt_in_and_skips_drafts(self):
        client = self.client
        releases = [{"tag_name": "0.8.0-beta.3", "draft": True},
                    {"tag_name": "0.8.0-beta.1"}, {"tag_name": "0.7.0"}, {"tag_name": "0.8.0-beta.2"}]
        config = client.load_config()
        self.assertEqual(client.select_release(releases, config["channel"])["tag_name"], "0.7.0")
        client.write_config(dict(config, channel="beta"))
        self.assertEqual(client.select_release(releases, client.load_config()["channel"])["tag_name"],
                         "0.8.0-beta.2")

        releases[0]["draft"] = False
        self.assertEqual(client.select_release(releases, "beta")["tag_name"], "0.8.0-beta.3")
        self.assertEqual(client.select_release(releases, "stable")["tag_name"], "0.7.0")
        releases.append({"tag_name": "0.8.0-beta.4", "prerelease": True})
        self.assertEqual(client.select_release(releases, "beta")["tag_name"], "0.8.0-beta.4")
        releases.append({"tag_name": "0.8.0-beta.5", "prerelease": True})
        self.assertEqual(client.select_release(releases, "beta")["tag_name"], "0.8.0-beta.5")
        self.assertEqual(client.select_release(releases, "stable")["tag_name"], "0.7.0")

    def test_beta_clients_keep_a_newer_browser_out_of_arch_sync(self):
        # The updater inside the incoming package cannot fix dependency
        # preparation performed by the already installed client.
        components = json.loads((ROOT / "release/components.json").read_text())["components"]
        rows = {item["package"]: item for item in components}
        browser = "nodalix-brujula"
        self.assertTrue(rows[browser]["required"])
        target = (ROOT / "VERSION").read_text().strip()
        dependencies = {}
        for package in ("nodalix-release", "nodalix-session"):
            dependencies[package] = subprocess.check_output(
                ["bash", "-eu", "-c", 'source "$1"; printf "%s\\n" "${depends[@]}"',
                 "dependencies", ROOT / "packaging" / package / "PKGBUILD"], text=True
            ).splitlines()
        for version, commit in BETA_CLIENTS.items():
            with self.subTest(version=version):
                client = load_client(self.directory / version, commit, version)
                self.assertEqual(client.current_version(), version)
                self.assertEqual(client.PUBLIC_KEY_PATH.read_bytes(), self.client.PUBLIC_KEY_PATH.read_bytes())
                releases = [{"tag_name": tag} for tag in ("0.7.0", version, "0.8.0-beta.5")]
                self.assertEqual(client.select_release(releases, "beta")["tag_name"], "0.8.0-beta.5")
                self.assertEqual(client.select_release(releases, "stable")["tag_name"], "0.7.0")
                with patch.object(client, "package_installed", return_value=False), \
                        patch.object(client.subprocess, "run", side_effect=[
                            subprocess.CompletedProcess([], 0, f"{browser} 99.0.0-1\n"),
                            subprocess.CompletedProcess([], 0, "1\n"),
                        ]):
                    packages = [item["package"] for item in client.selected_components({"components": components})]
                self.assertNotIn(browser, packages)
                for package in ("nodalix-gnome", "nodalix-session", "nodalix-release"):
                    self.assertIn(package, packages)
                metadata = [{"pkgname": [name], "depend": dependencies.get(name, [])} for name in packages]
                with patch.object(client, "package_metadata", side_effect=metadata), \
                        patch.object(client, "set_status"), \
                        patch.object(client.subprocess, "run", return_value=subprocess.CompletedProcess([], 0, "")) as run:
                    client.prepare_gnome_dependencies(packages, target)
                self.assertEqual(run.call_count, 1)
                command = run.call_args.args[0]
                self.assertEqual(command[:2], ["pacman", "-Syu"])
                self.assertFalse(any(arg.startswith(browser) for arg in command))
                for dependency in ("xorg-xwayland", "xwayland-satellite", "python-gobject"):
                    self.assertIn(dependency, command)

    def test_cursor_directory_to_alias_with_shipped_preflight(self):
        src = self.directory / "src"
        shutil.copytree(ROOT / "packaging/nodalix-cursor-theme", src)
        theme = src / "Nodalix"
        (theme / "cursors").mkdir(parents=True)
        scalable = theme / "cursors_scalable"
        (scalable / "default").mkdir(parents=True)
        (scalable / "default/metadata.json").write_text("{}")
        (scalable / "wayland-cursor").symlink_to("default")
        staged = self.directory / "package"
        subprocess.run(["bash", "-eu", "-c", """
            srcdir=$PWD
            pkgdir=$1
            source PKGBUILD
            mkdir "nodalix-icon-theme-$_theme_commit"
            touch "nodalix-icon-theme-$_theme_commit/LICENSE"
            package
        """, "package", str(staged)], cwd=src, check=True)
        alias = Path("usr/share/nodalix/cursor-theme/Nodalix/cursors_scalable/wayland-cursor")
        self.assertFalse(os.path.lexists(staged / alias))
        root = self.directory / "root"
        (root / alias).mkdir(parents=True)
        (root / alias / "metadata.json").write_text("legacy")

        def conflicts():
            paths = [str(p.relative_to(staged)) for p in staged.rglob("*")
                     if p.is_symlink() or p.is_file()]
            return self.client.package_conflicts(
                ["cursor"], root=root, owner_lookup=lambda _: None,
                payload_reader=lambda _: ("nodalix-cursor-theme", paths))

        self.assertEqual(conflicts(), [])
        (staged / alias).symlink_to("default")
        self.assertTrue(conflicts(), "beta 2 must reproduce the old client conflict")
        (staged / alias).unlink()
        shutil.rmtree(root / alias)
        (root / alias).symlink_to("default")
        self.assertEqual(conflicts(), [])
        subprocess.run(["sh", str(src / "migrate-cursor-theme")], check=True,
                       env=dict(os.environ, NODALIX_ROOT=str(staged)))
        mirror = staged / "usr/share/icons/Nodalix/cursors_scalable/wayland-cursor"
        self.assertEqual(mirror.readlink(), Path("default"))
        self.assertTrue((mirror / "metadata.json").is_file())

    def test_release_offers_native_session_and_requires_trusted_signature(self):
        client = self.client
        self.assertEqual(client.PUBLIC_KEY_PATH.read_bytes(), (ROOT / "updater/release.pub").read_bytes())
        definition = ROOT / "release/components.json"
        with patch.object(sys, "path", sys.path.copy()):
            tooling = runpy.run_path(str(ROOT / "tools/generate-manifest.py"))
        for item in json.loads(definition.read_text())["components"]:
            pkgver = tooling["to_pkgver"](item["version"])
            name = f"{item['package']}-{pkgver}-1-x86_64.pkg.tar.zst"
            (self.directory / name).write_bytes(b"fixture")
        manifest = tooling["generate"](ROOT / "VERSION", definition, self.directory)
        client.validate_manifest(manifest)
        self.assertLessEqual(client.compare_versions(manifest["minimum_version"], client.current_version()), 0)
        self.assertGreater(client.compare_versions(manifest["version"], client.current_version()), 0)
        with patch.object(client, "package_installed", return_value=False):
            required = {item["package"]: item for item in client.selected_components(manifest)}
        self.assertEqual(required["nodalix-session"]["id"], "native-session")
        self.assertEqual(required["nodalix-session"]["restart"], "system")
        self.assertEqual(required["nodalix-session"]["version"], manifest["version"])
        release = {"assets": [{"name": "nodalix-manifest.json", "url": "https://example.invalid/fixture"}]}
        with patch.object(client, "request", return_value=(json.dumps(manifest).encode(), {})):
            with self.assertRaisesRegex(client.IntegrityError, "not signed"):
                client.manifest_for(release, client.load_config())
