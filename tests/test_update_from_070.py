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


def load_client(directory):
    for name in ("nodalix-updater", "updater.json", "release.pub", "migrations/__init__.py",
                 "migrations/registry.py", "migrations/to_0_2_0.py", "migrations/to_0_5_1.py"):
        target = directory / name
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(subprocess.check_output(["git", "show", f"{CLIENT}:updater/{name}"], cwd=ROOT))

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
    client.RELEASE_PATH.write_text("VERSION_ID=0.7.0\n")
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
