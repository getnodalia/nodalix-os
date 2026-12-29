"""Portable local desktop helpers: migration, launch arguments and Steam data."""
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest import mock
from test_gnome_transition_030 import BRIDGE

ROOT = Path(__file__).resolve().parents[1]


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, ROOT / path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


STEAM = load('steam_sync', 'integrations/scripts/steam-desktop-sync.py')
MODE = load('auto_gamemode', 'integrations/scripts/steam-auto-gamemode.py')
MIGRATION = load('user_031', 'gnome/migration/user-031.py')


class SteamTests(unittest.TestCase):
    def test_external_library_and_incomplete_downloads(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp) / 'Steam'
            external = Path(temp) / 'external'
            (root / 'steamapps').mkdir(parents=True)
            (external / 'steamapps').mkdir(parents=True)
            (root / 'steamapps/libraryfolders.vdf').write_text(
                '"libraryfolders" { "0" { "path" "' + str(external) + '" } }')
            for appid, name, flags in [('7', 'A Game', '4'), ('8', 'Downloading', '2'),
                                       ('9', 'Proton 10', '4')]:
                (external / 'steamapps' / f'appmanifest_{appid}.acf').write_text(
                    f'"AppState" {{ "appid" "{appid}" "name" "{name}" "StateFlags" "{flags}" }}')
            self.assertEqual(STEAM.installed([root]), {'7': ('A Game', root)})

    def test_launcher_preserves_actions_custom_keys_and_original_backup(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            apps = root / 'applications'
            apps.mkdir()
            entry = apps / 'my-game.desktop'
            original = ('[Desktop Entry]\nName=Personal name\nExec=steam steam://run/7\n'
                        'StartupWMClass=my-native-game\nIcon=my-custom-icon\n'
                        '[Desktop Action Save]\nName=Save\nExec=custom-command\n')
            entry.write_text(original)
            with mock.patch.object(STEAM, 'installed', return_value={'7': ('Game', root)}), \
                 mock.patch.object(STEAM, 'cached_icon', return_value=None), \
                 mock.patch.object(STEAM, 'window_classes', return_value={'7': 'other'}):
                _, changed = STEAM.sync([root], apps, root / 'icons', root / 'state')
            self.assertEqual(changed, [])
            self.assertEqual(entry.read_text(), original)

    def test_no_games_skips_the_x11_scan(self):
        with mock.patch.object(STEAM, 'window_classes') as window_classes:
            self.assertEqual(STEAM.sync([], None, None, None), ({}, []))
        window_classes.assert_not_called()

    def test_icon_cache_invalidates_when_an_image_changes_or_disappears(self):
        import gi
        gi.require_version('GdkPixbuf', '2.0')
        from gi.repository import GdkPixbuf

        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            source = root / 'appcache/librarycache/7_icon.png'
            source.parent.mkdir(parents=True)
            icons = root / 'icons'
            pixbuf = GdkPixbuf.Pixbuf.new(GdkPixbuf.Colorspace.RGB, True, 8, 32, 32)
            pixbuf.fill(0xff0000ff)
            pixbuf.savev(str(source), 'png', [], [])
            first = {}
            target = Path(STEAM.cached_icon(root, '7', icons, {}, first))
            with mock.patch.object(GdkPixbuf.Pixbuf, 'new_from_file') as decode:
                second = {}
                self.assertEqual(STEAM.cached_icon(root, '7', icons, first, second), str(target))
                decode.assert_not_called()
            self.assertEqual(first, second)

            pixbuf.fill(0x0000ffff)
            pixbuf.savev(str(source), 'png', [], [])
            revised = {}
            self.assertEqual(STEAM.cached_icon(root, '7', icons, second, revised), str(target))
            self.assertEqual(GdkPixbuf.Pixbuf.new_from_file(str(target)).get_pixels()[:4],
                             b'\x00\x00\xff\xff')
            target.unlink()
            self.assertEqual(STEAM.cached_icon(root, '7', icons, revised, {}), str(target))
            source.unlink()
            self.assertIsNone(STEAM.cached_icon(root, '7', icons, revised, {}))

    def test_native_game_and_proton_helper_classification(self):
        with tempfile.TemporaryDirectory() as temp:
            proc = Path(temp)
            (proc / 'environ').write_bytes(b'SteamAppId=7\0STEAM_COMPAT_INSTALL_PATH=/games/Test\0')
            (proc / 'exe').symlink_to('/games/Test/bin/game')
            self.assertEqual(MODE.game_info(proc), ('7', 'game'))
            (proc / 'exe').unlink()
            (proc / 'exe').symlink_to('/runtime/wine64')
            (proc / 'maps').write_text('000-111 r-xp 000 00:00 0 /games/Test/setup.exe\n')
            self.assertIsNone(MODE.game_info(proc))
            (proc / 'maps').write_text('000-111 r-xp 000 00:00 0 /games/Test/Game.exe\n')
            self.assertEqual(MODE.game_info(proc), ('7', 'Game.exe'))


class MigrationTests(unittest.TestCase):
    def test_bridge_accepts_031_and_rejects_mixed_package_versions(self):
        component = {'package': 'nodalix-updater', 'version': '0.3.1',
                     'asset': 'nodalix-updater-0.3.1-1-any.pkg.tar.zst',
                     'sha256': '0' * 64}
        manifest = {'schema_version': 1, 'version': '0.3.1', 'components': [component]}
        self.assertEqual(BRIDGE.select_bridge(manifest), component)
        component['version'] = '0.3.0'
        with self.assertRaises(ValueError):
            BRIDGE.select_bridge(manifest)

    def test_only_known_unit_prototypes_are_retired(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            config = root / 'config'
            units = config / 'systemd/user'
            units.mkdir(parents=True)
            name = 'steam-desktop-sync.timer'
            prototype = (ROOT / 'integrations/systemd' / name).read_text()
            (units / name).write_text(prototype)
            wants = units / 'graphical-session.target.wants'
            wants.mkdir()
            (wants / name).symlink_to(units / name)
            custom = units / 'steam-auto-gamemode.service'
            custom.write_text('[Service]\nExecStart=/custom/command\n')
            self.assertEqual(MIGRATION.retire_local_units(config, root / 'backup'), [name])
            self.assertEqual((root / 'backup/units' / name).read_text(), prototype)
            self.assertTrue(custom.exists())
            self.assertFalse((wants / name).is_symlink())
            self.assertTrue((root / 'backup/wants/graphical-session.target.wants' / name).is_symlink())
            self.assertEqual(MIGRATION.retire_local_units(config, root / 'backup'), [name])

    def test_only_replacements_reload_and_restart_the_user_manager(self):
        with mock.patch.object(MIGRATION.subprocess, 'run') as command:
            MIGRATION.restart_replacements([])
            command.assert_not_called()
            name = 'steam-desktop-sync.timer'
            MIGRATION.restart_replacements([name])
            self.assertEqual(command.call_args_list, [
                mock.call(['systemctl', '--user', 'daemon-reload'], check=True, timeout=15),
                mock.call(['systemctl', '--user', 'try-restart', name], check=True, timeout=30),
            ])
            command.reset_mock()
            command.side_effect = subprocess.TimeoutExpired('systemctl', 15)
            with self.assertRaises(subprocess.TimeoutExpired):
                MIGRATION.restart_replacements([name])
            command.assert_called_once_with(['systemctl', '--user', 'daemon-reload'],
                                            check=True, timeout=15)

    def test_only_unmodified_old_extensions_are_archived(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            folder = root / 'data/gnome-shell/extensions/test@example'
            folder.mkdir(parents=True)
            source = folder / 'extension.js'
            source.write_text('old source')
            prototypes = [{'uuid': folder.name, 'files': {
                'extension.js': hashlib.sha256(source.read_bytes()).hexdigest()}}]
            source.write_text('my custom source')
            MIGRATION.retire_extension_prototypes(root / 'data', root / 'backup', prototypes)
            self.assertTrue(source.exists())
            source.write_text('old source')
            MIGRATION.retire_extension_prototypes(root / 'data', root / 'backup', prototypes)
            self.assertFalse(source.exists())
            self.assertTrue((root / 'backup/extensions/test@example/extension.js').exists())

    def test_old_organizer_service_adopts_packaged_helper(self):
        with tempfile.TemporaryDirectory() as temp:
            root=Path(temp);units=root/'config/systemd/user';units.mkdir(parents=True)
            name='nodalix-app-organizer.service'
            prototype='[Unit]\nDescription=Nodalix automatic application organizer\nAfter=graphical-session.target\n\n[Service]\nType=oneshot\nExecStart=%h/.local/bin/nodalix-organize-apps\n\n[Install]\nWantedBy=default.target\n'
            (units/name).write_text(prototype)
            wants=units/'default.target.wants';wants.mkdir();(wants/name).symlink_to(units/name)
            custom=units/'nodalix-app-organizer.path';custom.write_text('[Path]\nPathChanged=/my/custom/apps\n')
            retired=MIGRATION.retire_local_units(root/'config',root/'backup')
            self.assertEqual(retired,[name]);self.assertTrue(custom.exists())
            self.assertFalse((units/name).exists());self.assertFalse((wants/name).is_symlink())
            self.assertEqual((root/'backup/units'/name).read_text(),prototype)

    def test_disabled_extension_is_preserved(self):
        settings = mock.Mock()
        settings.get_strv.side_effect = lambda key: (
            [] if key == 'enabled-extensions' else ['nodalix-startup-cursor@local'])
        MIGRATION.enable_startup_cursor(settings)
        settings.set_strv.assert_not_called()

    def test_imported_source_hashes_match(self):
        rows = json.loads((ROOT / 'gnome/extensions/snapshots.json').read_text())
        for row in rows:
            for name, expected in row['files'].items():
                source = ROOT / 'gnome/extensions' / row['uuid'] / name
                self.assertEqual(hashlib.sha256(source.read_bytes()).hexdigest(), expected, str(source))

    def test_startup_cursor_waits_for_a_visible_main_window(self):
        source = ROOT / 'gnome/extensions/nodalix-startup-cursor@local/extension.js'
        script = r'''
const fs = require('fs'), assert = require('assert');
let text = fs.readFileSync(process.argv[1], 'utf8')
    .replace(/^import .*;$/gm, '').replace('export default class', 'return class');
let now = 0, visible = false, completed = 0;
const Cursor = new Function('GLib', 'Meta', 'Shell', 'Extension', text)(
    {get_monotonic_time: () => now}, {WindowType: {NORMAL: 0}}, {}, class {});
const cursor = new Cursor(); cursor._seen = new Map();
cursor._notification = {get_startup_sequences: () => [{get_id: () => 'a',
    get_application_id: () => 'app.desktop', get_completed: () => false,
    complete: () => completed++}]};
cursor._windows = () => [{get_window_type: () => 0, minimized: false,
    get_compositor_private: () => ({is_mapped: () => visible})}];
cursor._check(); now = 10000000; cursor._check(); assert.equal(completed, 0);
visible = true; cursor._check(); now += 749999; cursor._check(); assert.equal(completed, 0);
now++; cursor._check(); assert.equal(completed, 1);
'''
        subprocess.run(['node', '-e', script, str(source)], check=True, capture_output=True)


if __name__ == '__main__':
    unittest.main()
