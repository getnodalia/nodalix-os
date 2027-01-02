"""Non-destructive checks for the native ISO and the privileged setup boundary."""
import io
import json
import os
from pathlib import Path
import runpy
import shutil
import subprocess
import sys
import tempfile
import types
import unittest
from unittest import mock

from seat_fixture import stage_seat

ROOT = Path(__file__).resolve().parents[1]
BACKEND = runpy.run_path(str(ROOT / 'iso/installer/nodui_backend.py'))
BUILDER = runpy.run_path(str(ROOT / 'tools/build-iso.py'))
FIELDS = ['NODUI1', 'es_ES', 'es', 'Europe/Madrid', 'nodalix', 'vda',
          '68719476736', '19', 'ext4', '40960', 'ana', 'BORRAR vda', 'only test data', '']


def parse(fields):
    return BACKEND['parse'](io.BytesIO(('\n'.join(fields)+'\n').encode()), lambda args: args)


def profile_module():
    module = types.ModuleType('archinstall.default_profiles.profile')
    module.DisplayServerType = types.SimpleNamespace(Wayland='wayland')
    module.ProfileType = types.SimpleNamespace(DesktopEnv='desktop')
    module.Profile = object
    with mock.patch.dict(sys.modules, {module.__name__: module}):
        return runpy.run_path(str(ROOT/'iso/installer/nodalix_profile.py'))


class SetupTests(unittest.TestCase):
    def test_install_failure_reports_only_fixed_phase_codes(self):
        classify = BACKEND['failure_code']
        self.assertEqual(classify(ValueError('profile')), 'profile')
        self.assertEqual(classify(ValueError('private-output')), 'failed')
        self.assertEqual(classify(subprocess.CalledProcessError(1, ['secret'])), 'failed')

        for command, expected in [
            (['pacman', '-U'], 'packages'),
            (['pacman', '-Q'], 'packages'),
            (['nodalix-gnome-migrate', '--system'], 'migration'),
            (['glib-compile-schemas', '/usr/share/glib-2.0/schemas'], 'migration'),
            (['python3', '/var/cache/nodalix-installer/finish-hardware.py'], 'hardware'),
            (['python3', 'other'], 'failed'),
        ]:
            with self.subTest(command=command):
                error = subprocess.CalledProcessError(
                    1, ['arch-chroot', '/mnt', *command, 'secret'], stderr='private-output')
                self.assertEqual(classify(error), expected)

        def minimal_installation():
            raise RuntimeError('private-output')

        for module, expected in [('archinstall.lib.installer', 'base'), ('unrelated', 'failed')]:
            with mock.patch.dict(minimal_installation.__globals__, __name__=module):
                with self.subTest(module=module):
                    try:
                        minimal_installation()
                    except RuntimeError as exc:
                        self.assertEqual(classify(exc), expected)

    def test_preflight_accepts_only_the_full_ack_and_redacts_unknown_output(self):
        verify = runpy.run_path(str(ROOT/'tools/ci-live-native.py'))['verify_response']
        verify(subprocess.CompletedProcess([], 0, 'verify\nverified\n'), 'ext4')
        for status, output, reason in [
                (1, 'verify\nerror profile\n', 'profile'),
                (1, 'verify\nverified\n', 'unexpected response'),
                (0, 'verified\n', 'unexpected response'),
                (0, 'verify\nverified\nsecret-value\n', 'unexpected response'),
                (1, 'error secret-value\n', 'unexpected response'),
                (1, '', 'unexpected response')]:
            with self.assertRaises(RuntimeError) as error:
                verify(subprocess.CompletedProcess([], status, output, 'secret-value'), 'btrfs')
            self.assertEqual(str(error.exception), f'Native setup preflight failed for btrfs ({reason})')

    def test_only_the_explicit_desktop_boot_skips_setup(self):
        script = (ROOT / 'iso/installer/nodalix-live-setup').read_text()
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            (root / 'VERSION').touch()
            cmdline = root / 'cmdline'
            script = (script.replace('/run/archiso/bootmnt', folder)
                      .replace('/usr/share/nodalix-installer/VERSION', str(root / 'VERSION'))
                      .replace('/proc/cmdline', str(cmdline))
                      .replace('/usr/bin/nodalix-settings', '/usr/bin/echo'))
            for line, expected in [('quiet', '--install'), ('nodalix.mode=desktop quiet', ''),
                                   ('xnodalix.mode=desktop', '--install'),
                                   ('nodalix.mode=desktop2', '--install'),
                                   ('quiet nodalix.mode=desktop', '')]:
                with self.subTest(line=line):
                    cmdline.write_text(line+'\n')
                    result = subprocess.run(['/bin/sh', '-c', script], text=True,
                                            check=True, capture_output=True)
                    self.assertEqual(result.stdout.strip(), expected)

    def test_request_has_no_path_or_option_escape(self):
        request = parse(FIELDS)
        self.assertEqual(request['settings'], ['--regional', 'es_ES', 'es', 'Europe/Madrid',
                                               '--hostname', 'nodalix'])
        self.assertEqual(request['name'], 'vda')
        for index, value in [(0, 'NODUI2'), (5, '../vda'), (5, '/dev/vda'), (5, 'vda1'),
                             (6, '0x1234'), (7, '0'), (8, 'swap'), (9, '-1'),
                             (10, 'root'), (10, 'nodalix'), (10, 'a/b'), (10, '--sudo'),
                             (11, 'BORRAR vdb'), (12, 'a\nb'), (12, 'x'*129),
                             (12, ' '*20), (12, 'short'), (13, FIELDS[12]), (13, 'a'*4200)]:
            data = FIELDS.copy()
            data[index] = value
            if index == 5:
                data[11] = 'BORRAR ' + value
            with self.subTest(field=index), self.assertRaises(ValueError):
                parse(data)
        for data in [FIELDS[:-1], FIELDS+['--silent']]:
            with self.assertRaises(ValueError):
                parse(data)

    def test_disk_must_match_size_access_and_entire_tree(self):
        request = parse(FIELDS)
        disk = dict(name='vda', type='disk', size=request['size'], ro=False, rm=False,
                    tran='virtio', mountpoints=[None], **{'log-sec': 512})
        inspect = BACKEND['inspect_tree']
        self.assertEqual(inspect(disk, request), 512)
        for change in [dict(type='rom'), dict(tran='usb'), dict(name='sda'), dict(size=1),
                       dict(ro=True), dict(rm=True), dict(mountpoints=['/run/archiso']),
                       {'log-sec': 0}]:
            with self.assertRaisesRegex(ValueError, 'disk'):
                inspect({**disk, **change}, request)
        child = dict(name='vda1', type='part', ro=False, mountpoints=[])
        self.assertEqual(inspect(dict(disk, children=[child]), request), 512)
        for change in [dict(mountpoints=['[SWAP]']), dict(mountpoints=['/mnt']),
                       dict(type='crypt'), dict(children=[child]), dict(ro=True)]:
            with self.assertRaisesRegex(ValueError, 'disk'):
                inspect(dict(disk, children=[{**child, **change}]), request)

    def test_partition_map_and_luks_ids_are_bound_to_actual_partitions(self):
        request = parse(FIELDS)
        for sector in [512, 4096]:
            for uefi in [True, False]:
                for fs in ['ext4', 'btrfs']:
                    config = BACKEND['layout'](dict(request, key='independent disk key',
                                                     filesystem=fs), sector, uefi)
                    self.assertNotIn('independent disk key', json.dumps(config))
                    self.assertNotIn(FIELDS[12], json.dumps(config))
                    mod, = config['device_modifications']
                    self.assertEqual(mod['device'], '/dev/vda')
                    self.assertTrue(mod['wipe'])
                    parts = mod['partitions']
                    self.assertEqual([p['mountpoint'] for p in parts], ['/boot', '/', '/home'])
                    self.assertEqual([p['fs_type'] for p in parts], ['fat32', fs, fs])
                    self.assertEqual('esp' in parts[0]['flags'], uefi)
                    self.assertEqual([p['start']['value'] for p in parts], [1, 2049, 43009])
                    self.assertEqual([p['size']['value'] for p in parts], [2048, 40960, 22523])
                    self.assertEqual(parts[1]['start']['sector_size']['value'], sector)
                    self.assertEqual(config['disk_encryption']['partitions'],
                                     [p['obj_id'] for p in parts[1:]])
        simple = BACKEND['layout'](dict(request, root=0), 512, True)
        self.assertNotIn('disk_encryption', simple)
        self.assertEqual(len(simple['device_modifications'][0]['partitions']), 2)

    def test_rejects_small_roots_homes_and_legacy_oversize_targets(self):
        for change in [dict(size=32 << 30, root=0), dict(root=32767), dict(root=55292),
                       dict(size=2**41), dict(root=2**60)]:
            with self.assertRaisesRegex(ValueError, 'layout'):
                BACKEND['layout']({**parse(FIELDS), **change}, 512, False)

    def test_full_session_is_staged_and_checked_before_install(self):
        native_files = profile_module()['native_files']
        with tempfile.TemporaryDirectory() as work:
            profile, stage, binaries = [Path(work)/name for name in ('profile', 'stage', 'bin')]
            root = profile/'airootfs'
            payload = root/'usr/share/nodalix-installer'
            payload.mkdir(parents=True)
            stage.mkdir()
            binaries.mkdir()
            with self.assertRaises(ValueError):
                BUILDER['stage_native_session'](profile, stage)
            for name in 'compositor capture clock dock idle launcher lock login notifications osd panel polkit quick'.split():
                app = binaries / ('nodalix-' + name)
                app.write_text('fixture')
                app.chmod(0o755)
            subprocess.run(['bash', str(ROOT/'compositor/packaging/stage.sh'), str(binaries), str(stage)], check=True)
            stage_seat(stage)
            BUILDER['stage_native_session'](profile, stage)
            self.assertEqual(len(native_files(payload, root)), 40)
            seat = root/'usr/lib/systemd/system/nodalix-native-seat.service'
            self.assertTrue(seat.is_file())
            self.assertIn('OnFailure=getty@tty2.service', seat.read_text())
            dock_schema = root/'usr/share/glib-2.0/schemas/os.nodalix.dock.gschema.xml'
            self.assertTrue(dock_schema.is_file())
            app_schema = dock_schema.with_name('os.nodalix.appearance.gschema.xml')
            self.assertTrue(app_schema.is_file())
            with tempfile.TemporaryDirectory() as output:
                subprocess.run(['glib-compile-schemas', '--strict', '--dry-run',
                                '--schema-file', str(dock_schema), '--schema-file', str(app_schema),
                                '--targetdir', output], check=True)
            # pacman installs Archivador after archiso populated airootfs.
            # Both D-Bus activations and their portal filenames must coexist.
            share = root/'usr/share'
            chooser = ROOT/'apps/archivador/data'
            for folder, name in [('xdg-desktop-portal/portals', 'nodalix.portal'),
                                 ('dbus-1/services', 'org.freedesktop.impl.portal.desktop.nodalix.service')]:
                with (share/folder/name).open('xb') as dest:
                    dest.write((chooser/name).read_bytes())
            portal = share/'xdg-desktop-portal'
            prefs = (portal/'nodalix-portals.conf').read_text().splitlines()
            self.assertIn("org.freedesktop.impl.portal.Settings=nodalix-appearance;gtk", prefs)
            appearance = (portal / "portals/nodalix-appearance.portal").read_text().splitlines()
            name = "org.freedesktop.impl.portal.desktop.nodalix.appearance"
            self.assertIn("DBusName=" + name, appearance)
            self.assertIn("Interfaces=org.freedesktop.impl.portal.Settings", appearance)
            self.assertIn("UseIn=Nodalix", appearance)
            activation = (share / "dbus-1/services" / (name + ".service")).read_text().splitlines()
            self.assertIn("Name=" + name, activation)
            self.assertIn("Exec=/usr/lib/nodalix/shell/nodalix-panel --settings-portal", activation)
            for backend, interface, executable in [
                    ('nodalix', 'FileChooser', '/usr/bin/nodalix-archivador'),
                    ('nodalix-capture', 'Screenshot', '/usr/lib/nodalix/shell/nodalix-capture')]:
                self.assertIn(f'org.freedesktop.impl.portal.{interface}={backend}', prefs)
                config = (portal/'portals'/f'{backend}.portal').read_text().splitlines()
                self.assertIn(f'Interfaces=org.freedesktop.impl.portal.{interface}', config)
                bus = next(line.split('=', 1)[1] for line in config if line.startswith('DBusName='))
                service = (share/'dbus-1/services'/f'{bus}.service').read_text().splitlines()
                self.assertIn('Name='+bus, service)
                self.assertIn(f'Exec={executable} --portal', service)
            self.assertEqual(len(native_files(payload, root)), 40)
            (root/'usr/lib/nodalix/shell/nodalix-panel').write_text('tampered')
            with self.assertRaisesRegex(ValueError, 'checksum'):
                native_files(payload, root)
            (payload/'native-session.json').write_text('{"../../etc/passwd": "x"}')
            with self.assertRaisesRegex(ValueError, 'manifest'):
                native_files(payload, root)

    def test_archiso_restores_only_the_native_executables(self):
        native_files = profile_module()['native_files']
        with tempfile.TemporaryDirectory() as work:
            profile, stage, binaries, live = [Path(work)/name for name in ('profile', 'stage', 'bin', 'live')]
            payload = Path('usr/share/nodalix-installer')
            root = profile / 'airootfs'
            (root/payload).mkdir(parents=True)
            stage.mkdir()
            binaries.mkdir()
            shell = Path('usr/lib/nodalix/shell')
            parts = 'appmenu compositor capture clock dock idle launcher lock login notifications osd panel polkit quick'
            expected = {shell / ('nodalix-' + part) for part in parts.split()}
            for path in expected:
                binary = binaries/path.name
                binary.write_text('#!/bin/sh\nexit 0\n')
                binary.chmod(0o755)
            subprocess.run(['bash', str(ROOT/'compositor/packaging/stage.sh'), str(binaries), str(stage)], check=True)
            stage_seat(stage)
            expected.update({
                Path('usr/lib/nodalix/login/start-greeter'),
                Path('usr/lib/nodalix/login/greetd'),
                Path('usr/lib/systemd/system-generators/nodalix-login'),
            })
            definition = profile/'profiledef.sh'
            definition.write_text('file_permissions=(["/etc/shadow"]="0:0:400")\n')
            BUILDER['stage_native_session'](profile, stage)
            # Reproduce mkarchiso's copy before it applies the profile overrides.
            subprocess.run(['cp', '-af', '--no-preserve=ownership,mode', str(root), str(live)], check=True)
            with self.assertRaisesRegex(ValueError, 'permissions'):
                native_files(live/payload, live)
            script = '''set -eu
declare -A file_permissions=()
source "$1"
for path in "${!file_permissions[@]}"; do
    printf '%s %s\\n' "$path" "${file_permissions[$path]}"
done'''
            result = subprocess.run(['bash', '-c', script, 'archiso', str(definition)],
                                    check=True, text=True, capture_output=True)
            rules = dict(line.split() for line in result.stdout.splitlines())
            self.assertEqual(rules.pop('/etc/shadow'), '0:0:400')
            self.assertEqual(rules, {'/'+str(path): '0:0:755' for path in expected})
            for path in expected:
                (live/path).chmod(int(rules['/'+str(path)].split(':')[2], 8))
            files = native_files(live/payload, live)
            self.assertEqual({Path(name) for name, path in files if os.access(path, os.X_OK)}, expected)
            for invalid in (0o644, 0o700, 0o777, 0o4755):
                (live/shell/'nodalix-dock').chmod(invalid)
                with self.assertRaisesRegex(ValueError, 'permissions.*nodalix-dock'):
                    native_files(live/payload, live)

    def test_installed_session_is_verified_against_the_live_manifest_and_its_own_schemas(self):
        cls = profile_module()['NodalixProfile']
        profile = object.__new__(cls)
        with tempfile.TemporaryDirectory() as work:
            folder = Path(work)
            live, stage, binaries, target = [folder / part for part in ('live', 'stage', 'bin', 'target')]
            payload = live / 'airootfs/usr/share/nodalix-installer'
            payload.mkdir(parents=True)
            stage.mkdir()
            binaries.mkdir()
            for part in BUILDER['SESSION_PARTS']:
                app = binaries / ('nodalix-' + part)
                app.write_text('fixture')
                app.chmod(0o755)
            subprocess.run(['bash', str(ROOT/'compositor/packaging/stage.sh'), str(binaries), str(stage)], check=True)
            stage_seat(stage)
            BUILDER['stage_native_session'](live, stage)
            shutil.copytree(stage, target)
            schemas = target / 'usr/share/glib-2.0/schemas'
            schema = schemas / 'os.nodalix.dock.gschema.xml'
            appearance = schemas / 'os.nodalix.appearance.gschema.xml'
            alternate = folder / 'other-schemas'
            alternate.mkdir()
            # A working live schema must never mask a missing or stale target database.
            for dest in (alternate, schemas):
                subprocess.run(['glib-compile-schemas', '--strict', '--schema-file', str(schema),
                                '--schema-file', str(appearance), '--targetdir', str(dest)], check=True)
            with mock.patch.dict(cls.verify_installed_session.__globals__, PAYLOAD=payload,
                                 GSETTINGS=shutil.which('gsettings')), \
                    mock.patch.dict(os.environ, GSETTINGS_SCHEMA_DIR=str(alternate)):
                profile.verify_installed_session(target)
                dock = target / 'usr/lib/nodalix/shell/nodalix-dock'
                dock.chmod(0o644)
                with self.assertRaisesRegex(ValueError, 'permissions'):
                    profile.verify_installed_session(target)
                dock.chmod(0o755)
                panel = target / 'usr/lib/nodalix/shell/nodalix-panel'
                panel.write_text('altered')
                with self.assertRaisesRegex(ValueError, 'checksum'):
                    profile.verify_installed_session(target)
                panel.write_text('fixture')
                desktop = target / 'usr/share/wayland-sessions/nodalix-native.desktop'
                desktop.unlink()
                with self.assertRaisesRegex(ValueError, 'checksum'):
                    profile.verify_installed_session(target)
                shutil.copy2(stage / desktop.relative_to(target), desktop)
                (schemas / 'gschemas.compiled').unlink()
                with self.assertRaisesRegex(ValueError, 'incomplete'):
                    profile.verify_installed_session(target)
                # An up-to-date dock alone cannot stand in for the appearance schema.
                subprocess.run(['glib-compile-schemas', '--strict', '--schema-file', str(schema),
                                '--targetdir', str(schemas)], check=True)
                with self.assertRaisesRegex(ValueError, 'incomplete'):
                    profile.verify_installed_session(target)
                stale = folder / 'old.gschema.xml'
                stale.write_text(schema.read_text().replace('click-action', 'old-action'))
                subprocess.run(['glib-compile-schemas', '--strict', '--schema-file', str(stale),
                                '--schema-file', str(appearance), '--targetdir', str(schemas)], check=True)
                with self.assertRaisesRegex(ValueError, 'incomplete'):
                    profile.verify_installed_session(target)

    def test_desktop_providers_and_gdm_are_installed_together(self):
        cls = profile_module()['NodalixProfile']
        profile = object.__new__(cls)
        with mock.patch.dict(cls.packages.fget.__globals__, PAYLOAD=ROOT/'iso/installer'):
            early = set(profile.packages)
            self.assertTrue({'seatd', 'networkmanager'} <= early)
            self.assertTrue({'gdm', 'gnome-session', 'xdg-desktop-portal-gnome',
                             'gnome-shell', 'nautilus'}.isdisjoint(early))
            self.assertNotIn('gdm', profile.services)
        for fail in (True, False):
            with self.subTest(fail=fail), tempfile.TemporaryDirectory() as work:
                source = Path(work)
                target = source/'target'
                (target/'etc').mkdir(parents=True)
                (target/'etc/arch-release').touch()
                (source/'overlay').mkdir()
                (source/'finish-hardware.py').touch()
                package = source/'nodalix-example.pkg.tar.zst'
                package.touch()
                operations = []

                def run(cmd, *, check):
                    self.assertTrue(check)
                    operations.append(cmd[2:])
                    if fail and cmd[2:4] == ['pacman', '-Q']:
                        raise subprocess.CalledProcessError(1, cmd)

                session = types.SimpleNamespace(target=target, enable_service=operations.append)
                with mock.patch.dict(cls.post_install.__globals__, PAYLOAD=source,
                                     verified_packages=lambda: [package], native_files=lambda: []), \
                        mock.patch('subprocess.run', run):
                    if fail:
                        with self.assertRaises(subprocess.CalledProcessError):
                            profile.post_install(session)
                        self.assertEqual(len(operations), 2)
                    else:
                        profile.post_install(session)
                        self.assertIn('gdm', operations[-2])
                self.assertEqual(operations[0][:3], ['pacman', '-U', '--noconfirm'])
                self.assertEqual(operations[1], ['pacman', '-Q', 'gdm', 'gnome-session',
                                                  'xdg-desktop-portal-gnome', 'nodalix-gnome-shell',
                                                  'nodalix-archivador'])

    def test_installer_accepts_only_matching_installable_manifests(self):
        profile = profile_module()
        with tempfile.TemporaryDirectory() as work:
            payload = Path(work)
            packages = payload/'packages'
            packages.mkdir()
            asset = packages/'nodalix-release.pkg.tar.zst'
            asset.write_bytes(b'pkg')
            item = dict(asset=asset.name, required=True, size=3, sha256=profile['sha256'](asset))
            for version, channel in [('0.7.0', 'stable'), ('0.8.0-beta.1', 'beta')]:
                (payload/'VERSION').write_text(version)
                manifest = dict(version=version, channel=channel, components=[item])
                path = packages/'nodalix-manifest.json'
                path.write_text(json.dumps(manifest))
                self.assertEqual(profile['verified_packages'](payload), [asset])
                for changed in [dict(version='0.8.0-beta.2'),
                                dict(channel='beta' if channel == 'stable' else 'stable')]:
                    path.write_text(json.dumps(dict(manifest, **changed)))
                    with self.assertRaises(ValueError):
                        profile['verified_packages'](payload)
            path.write_text(json.dumps(manifest))
            asset.write_bytes(b'bad')
            with self.assertRaisesRegex(ValueError, 'checksum'):
                profile['verified_packages'](payload)
            for version in ('0.8.0-beta.2', '0.8.0-rc.1', '0.8.0-beta.1+other', 'invalid'):
                (payload/'VERSION').write_text(version)
                path.write_text(json.dumps(dict(manifest, version=version)))
                with self.assertRaisesRegex(ValueError, 'Unsupported'):
                    profile['verified_packages'](payload)

    def test_native_session_only_for_new_user(self):
        module = profile_module()
        cls = module['NodalixProfile']
        with tempfile.TemporaryDirectory() as temp, mock.patch('subprocess.run'):
            target = Path(temp)
            profile = object.__new__(cls)
            session = types.SimpleNamespace(target=target)
            profile.provision(session, [types.SimpleNamespace(username='ana')])
            selection = target/'var/lib/AccountsService/users/ana'
            self.assertIn('Session=nodalix-native\n', selection.read_text())
            self.assertEqual(selection.stat().st_mode & 0o777, 0o600)
            self.assertFalse(profile.provisioned)
            with self.assertRaises(ValueError):
                profile.provision(session, [types.SimpleNamespace(username='../../etc')])

    def test_completion_requires_boot_account_and_fstab(self):
        verify = BACKEND['verify_result']
        request = parse(FIELDS)
        with tempfile.TemporaryDirectory() as work:
            target = Path(work)
            session = types.SimpleNamespace(target=target, post_install_check=lambda: [])
            check_session = mock.Mock()
            profile = types.SimpleNamespace(provisioned=True, install_session=session,
                                            verify_installed_session=check_session)
            etc = target / 'etc'
            etc.mkdir()
            (etc/'passwd').write_text('ana:x:1000:1000::/home/ana:/bin/bash\n')
            (etc/'group').write_text('wheel:x:10:ana\n')
            (etc/'shadow').write_text('ana:example-test-value:1:0:99999:7:::\n')
            (target/'home/ana').mkdir(parents=True)
            alias = etc/'systemd/system/display-manager.service'
            alias.parent.mkdir(parents=True)
            unit = target/'usr/lib/systemd/system/gdm.service'
            unit.parent.mkdir(parents=True)
            entry = target/'usr/share/wayland-sessions/nodalix-native.desktop'
            entry.parent.mkdir(parents=True)
            binary = target/'usr/lib/nodalix/shell/nodalix-compositor'
            binary.parent.mkdir(parents=True)
            binary.touch(mode=0o755)
            selection = target/'var/lib/AccountsService/users/ana'
            selection.parent.mkdir(parents=True)
            valid = '[User]\nSession=nodalix-native\nXSession=nodalix-native\nSessionType=wayland\n'
            selection.write_text(valid)
            base = 'UUID=a / ext4 defaults 0 1\nUUID=b /boot vfat defaults 0 2\n'
            (etc/'fstab').write_text(base+'UUID=c /home ext4 defaults 0 2\n')
            original = Path.stat

            def disk_stat(path, *args, **kwargs):
                if path == target/'home/ana':
                    return types.SimpleNamespace(st_uid=1000)
                return original(path, *args, **kwargs)

            with mock.patch.object(Path, 'stat', disk_stat):
                with self.assertRaisesRegex(ValueError, 'incomplete'):
                    verify(profile, request, target)
                alias.symlink_to('/usr/lib/systemd/system/gdm.service')
                with self.assertRaisesRegex(ValueError, 'incomplete'):
                    verify(profile, request, target)
                unit.touch()
                entry.write_text('Exec=/usr/bin/false\n')
                with self.assertRaisesRegex(ValueError, 'incomplete'):
                    verify(profile, request, target)
                entry.write_text((ROOT/'compositor/data/nodalix-native.desktop').read_text())
                verify(profile, request, target)
                check_session.assert_called_once_with(target)
                alias.unlink()
                alias.symlink_to('/usr/lib/systemd/system/other.service')
                with self.assertRaisesRegex(ValueError, 'incomplete'):
                    verify(profile, request, target)
                alias.unlink()
                alias.symlink_to('../../../usr/lib/systemd/system/gdm.service')
                verify(profile, request, target)
                for bad in [valid.replace('[User]', '[Other]'), valid.replace('wayland', 'x11'),
                            valid.replace('XSession=nodalix-native', 'XSession=gnome'),
                            valid + 'Session=gnome\n', valid.replace('SessionType=wayland', '')]:
                    selection.write_text(bad)
                    with self.assertRaisesRegex(ValueError, 'incomplete'):
                        verify(profile, request, target)
                selection.write_text(valid)
                for problem in [ValueError('checksum'), FileNotFoundError(), subprocess.TimeoutExpired('gsettings', 10)]:
                    check_session.side_effect = problem
                    with self.assertRaisesRegex(ValueError, '^incomplete$'):
                        verify(profile, request, target)
                check_session.side_effect = None
                session.post_install_check = lambda: ['bootloader']
                with self.assertRaisesRegex(ValueError, 'incomplete'):
                    verify(profile, request, target)
                session.post_install_check = lambda: []
                (etc/'fstab').write_text(base)
                with self.assertRaisesRegex(ValueError, 'incomplete'):
                    verify(profile, request, target)
                (etc/'shadow').write_text('ana:!:1:0:99999:7:::\n')
                with self.assertRaisesRegex(ValueError, 'incomplete'):
                    verify(profile, dict(request, root=0), target)

    def test_config_descriptor_is_private_and_never_inherited(self):
        fd = BACKEND['memory_file']({'username': 'ana'})
        try:
            self.assertFalse(os.get_inheritable(fd))
            self.assertEqual(os.fstat(fd).st_mode & 0o777, 0o600)
            self.assertEqual(json.loads(os.read(fd, 512)), {'username': 'ana'})
        finally:
            os.close(fd)
