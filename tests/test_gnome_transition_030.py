"""0.2.4 ownership transitions, bridge integrity, boot boundary and backups."""
import hashlib
import importlib.machinery
import importlib.util
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest import mock
from test_updater import UPDATER, manifest, component
ROOT = Path(__file__).resolve().parents[1]

def load(name, path):
    spec=importlib.util.spec_from_loader(name,importlib.machinery.SourceFileLoader(name,str(ROOT/path)))
    module=importlib.util.module_from_spec(spec);spec.loader.exec_module(module);return module
SYSTEM=load('system_migration','gnome/session/nodalix-gnome-migrate')
BRIDGE=load('migration_bridge','updater/nodalix-migrate-gnome')

class MigrationTests(unittest.TestCase):
    def test_system_backups_sessions_and_idempotence(self):
        with tempfile.TemporaryDirectory() as temp:
            root=Path(temp)
            (root/'etc/systemd/system').mkdir(parents=True)
            (root/'etc/systemd/system/display-manager.service').symlink_to('/usr/lib/systemd/system/greetd.service')
            (root/'etc/greetd').mkdir();(root/'etc/greetd/config.toml').write_text('personal configuration')
            (root/'etc/passwd').write_text('fresh:x:1000:1000::/home/fresh:/bin/bash\nroot:x:0:0::/root:/bin/bash\n')
            accounts=root/'var/lib/AccountsService/users';accounts.mkdir(parents=True)
            (accounts/'daniel').write_text('[User]\nSession=hyprland\nLanguage=es_ES.UTF-8\nIcon=/home/daniel/avatar.png\n')
            (accounts/'custom').write_text('[User]\nSession=plasma\n')
            runner=mock.Mock()
            SYSTEM.migrate(root,runner)
            backup=root/'var/lib/nodalix-updater/migrations/gnome-0.3.0/files'
            self.assertEqual((backup/'etc/greetd/config.toml').read_text(),'personal configuration')
            self.assertEqual((backup/'etc/systemd/system/display-manager.service').readlink(),Path('/usr/lib/systemd/system/greetd.service'))
            self.assertIn('Session = nodalix',(accounts/'daniel').read_text())
            self.assertIn('Language = es_ES.UTF-8',(accounts/'daniel').read_text())
            self.assertIn('Icon = /home/daniel/avatar.png',(accounts/'daniel').read_text())
            self.assertIn('Session = nodalix',(accounts/'fresh').read_text())
            self.assertEqual((accounts/'custom').read_text(),'[User]\nSession=plasma\n')
            calls=runner.call_args_list
            self.assertTrue(any('gdm.service' in c.args[0] for c in calls))
            self.assertFalse(any(any(x in c.args[0] for x in ('--now','restart','reboot')) for c in calls))
            SYSTEM.migrate(root,runner)
            self.assertEqual(calls,runner.call_args_list)
            self.assertEqual((backup/'var/lib/AccountsService/users/daniel').read_text(),'[User]\nSession=hyprland\nLanguage=es_ES.UTF-8\nIcon=/home/daniel/avatar.png\n')
    def test_an_interrupted_run_with_links_can_be_repeated(self):
        with tempfile.TemporaryDirectory() as temp:
            root=Path(temp)
            (root/'etc/hypr/themes').mkdir(parents=True)
            (root/'etc/hypr/themes/current').symlink_to('/usr/share/nodalix/theme')
            backup=root/'var/lib/nodalix-updater/migrations/gnome-0.3.0/files/etc/hypr/themes'
            backup.mkdir(parents=True)
            (backup/'current').symlink_to('/usr/share/nodalix/theme')  # saved before the interruption
            SYSTEM.migrate(root,mock.Mock())
            self.assertFalse((root/'etc/hypr').exists())
            self.assertEqual((backup/'current').readlink(),Path('/usr/share/nodalix/theme'))
    def test_failure_not_marked_complete(self):
        with tempfile.TemporaryDirectory() as temp:
            root=Path(temp)
            runner=mock.Mock(side_effect=subprocess.CalledProcessError(1,['systemctl']))
            with self.assertRaises(subprocess.CalledProcessError):SYSTEM.migrate(root,runner)
            self.assertFalse((root/'var/lib/nodalix-updater/migrations/gnome-0.3.0/completed.json').exists())
    def test_reboot_pending_survives_status_reload_and_clears_at_boot(self):
        with tempfile.TemporaryDirectory() as temp, mock.patch.object(UPDATER,'STATUS_PATH',Path(temp)/'status'), mock.patch.object(UPDATER,'REBOOT_REQUIRED_PATH',Path(temp)/'run/reboot'):
            UPDATER.require_reboot('0.3.0')
            UPDATER.set_status('completed',reboot_mandatory=True,reboot_required=True)
            self.assertTrue(UPDATER.load_status()['reboot_mandatory'])
            with mock.patch.object(UPDATER.os,'geteuid',return_value=0), mock.patch.object(UPDATER,'current_version',return_value='0.3.0'), mock.patch.object(UPDATER,'release_info') as network:
                with self.assertRaises(UPDATER.BusyError):UPDATER.do_update({})
                network.assert_not_called()
            UPDATER.REBOOT_REQUIRED_PATH.unlink()
            self.assertFalse(UPDATER.load_status()['reboot_mandatory'])
            self.assertFalse(UPDATER.load_status()['reboot_required'])
    def test_split_and_declared_replacements_only(self):
        with tempfile.TemporaryDirectory() as temp:
            root=Path(temp);(root/'usr/bin').mkdir(parents=True)
            (root/'usr/bin/shared').touch()
            reader=lambda p:(p,['usr/bin/shared'] if p=='new-integrations' else [])
            kwargs=dict(root=root,payload_reader=reader,owner_lookup=lambda p:'old-shell')
            self.assertTrue(UPDATER.package_conflicts(['new-integrations'],**kwargs))
            self.assertEqual(UPDATER.package_conflicts(['new-integrations'],replacements={'old-shell'},**kwargs),[])
            self.assertEqual(UPDATER.package_conflicts(['new-integrations','old-shell'],**kwargs),[])
            with self.assertRaises(UPDATER.PackagePreflightError):
                UPDATER.package_conflicts(['a','b'],root=root,payload_reader=lambda p:(p,['usr/bin/shared']))
    def test_dependencies_use_candidate_providers_and_full_arch_upgrade(self):
        rows={'gnome':{'pkgname':['nodalix-gnome'],'depend':['gnome-shell','gnome-control-center','nodalix-integrations>=0.3.0']},'cc':{'pkgname':['nodalix-control-center'],'provides':['gnome-control-center=51.0']},'integrations':{'pkgname':['nodalix-integrations']}}
        with mock.patch.object(UPDATER,'package_metadata',side_effect=lambda p:rows[p]),mock.patch.object(UPDATER,'ensure_pacman_available'),mock.patch.object(UPDATER,'set_status'),mock.patch.object(UPDATER,'current_version',return_value='0.2.4'),mock.patch.object(UPDATER,'atomic_text'),mock.patch.object(UPDATER.subprocess,'run',return_value=subprocess.CompletedProcess([],0,stdout='ok')) as run:
            UPDATER.prepare_gnome_dependencies(list(rows),'0.3.0')
            self.assertEqual(run.call_args.args[0],
                             ['pacman','-Syu','--needed','--noconfirm','--ignore','linux-nodalix','gnome-shell'])
    def test_candidate_uses_full_manifest_validation(self):
        with tempfile.TemporaryDirectory() as temp:
            path=Path(temp);data=manifest(version='0.3.0');data['components'][0]['asset']='../../bad.pkg.tar.zst'
            (path/'nodalix-manifest.json').write_text(json.dumps(data))
            with self.assertRaises(UPDATER.ManifestError):UPDATER.candidate_info(path,{})

class BridgeTests(unittest.TestCase):
    def fixture(self,path,version='0.3.0'):
        asset=f'nodalix-updater-{version}-1-any.pkg.tar.zst';(path/asset).write_bytes(b'bridge')
        return {'schema_version':1,'version':version,'components':[{'package':'nodalix-updater','version':version,'asset':asset,'sha256':hashlib.sha256(b'bridge').hexdigest()}]}
    def beta_fixture(self, path):
        data = self.fixture(path, '0.8.0-beta.1')
        data['channel'] = 'beta'
        entry = data['components'][0]
        arch_asset = 'nodalix-updater-0.8.0beta.1-1-any.pkg.tar.zst'
        (path / entry['asset']).rename(path / arch_asset)
        entry['asset'] = arch_asset
        (path / 'VERSION').write_text(data['version'] + '\n')
        return data

    def test_only_the_local_ci_candidate_accepts_the_arch_beta_package(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp)
            data = self.beta_fixture(path)
            runner = mock.Mock(return_value=subprocess.CompletedProcess(
                [], 0, stdout='pkgname = nodalix-updater\npkgver = 0.8.0beta.1-1\n'))
            with mock.patch.object(BRIDGE, '__file__', str(path / 'updater/bridge')), \
                    mock.patch.dict(BRIDGE.os.environ, NODALIX_CI_CONTAINER='1'):
                BRIDGE.install_bridge(data, path, runner, offline=True)
                self.assertEqual(runner.call_args_list[1].args[0][-1],
                                 str(path / data['components'][0]['asset']))
                self.assertEqual(runner.call_args_list[2].args[0][-2:], ['--assets', str(path.resolve())])
                runner.reset_mock()
                with self.assertRaises(ValueError):
                    BRIDGE.install_bridge(data, path, runner)
                with mock.patch.dict(BRIDGE.os.environ, NODALIX_CI_CONTAINER='0'):
                    with self.assertRaises(ValueError):
                        BRIDGE.install_bridge(data, path, runner, offline=True)
                (path / 'VERSION').write_text('0.8.0-beta.2')
                with self.assertRaises(ValueError):
                    BRIDGE.install_bridge(data, path, runner, offline=True)
                runner.assert_not_called()

    def test_beta_bridge_rejects_mismatches_before_pacman(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp)
            data = self.beta_fixture(path)
            runner = mock.Mock(return_value=subprocess.CompletedProcess(
                [], 0, stdout='pkgname = nodalix-updater\npkgver = 0.8.0beta.1-2\n'))
            with mock.patch.object(BRIDGE, '__file__', str(path / 'updater/bridge')), \
                    mock.patch.dict(BRIDGE.os.environ, NODALIX_CI_CONTAINER='1'):
                for patch in [{'channel': 'stable'}, {'version': '0.8.0-beta.01'},
                              {'version': '0.8.0-rc.1'}, {'version': '0.3.0-beta.1'}]:
                    with self.subTest(patch=patch), self.assertRaises(ValueError):
                        BRIDGE.install_bridge({**data, **patch}, path, runner, offline=True)
                runner.assert_not_called()
                with self.assertRaises(ValueError):
                    BRIDGE.install_bridge(data, path, runner, offline=True)
                self.assertEqual(runner.call_count, 1)
                (path / data['components'][0]['asset']).write_bytes(b'changed')
                with self.assertRaises(ValueError):
                    BRIDGE.install_bridge(data, path, runner, offline=True)
                self.assertEqual(runner.call_count, 1)

    def test_bridge_accepts_stable_nodalix_050(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp)
            data = self.fixture(path, '0.5.0')
            runner = mock.Mock(return_value=subprocess.CompletedProcess(
                [], 0, stdout='pkgname = nodalix-updater\npkgver = 0.5.0-1\n'))
            BRIDGE.install_bridge(data, path, runner, offline=True)
            self.assertEqual(runner.call_args_list[1].args[0][-1],
                             str(path / 'nodalix-updater-0.5.0-1-any.pkg.tar.zst'))
            self.assertEqual(runner.call_args_list[2].args[0][-2:], ['--assets', str(path)])

    def test_bridge_installs_only_updater_before_full_update(self):
        with tempfile.TemporaryDirectory() as temp:
            path=Path(temp);data=self.fixture(path)
            runner=mock.Mock(return_value=subprocess.CompletedProcess([],0,stdout='pkgname = nodalix-updater\npkgver = 0.3.0-1\n'))
            BRIDGE.install_bridge(data,path,runner,offline=True)
            self.assertEqual(runner.call_args_list[1].args[0],['pacman','-U','--needed','--noconfirm',str(path/data['components'][0]['asset'])])
            self.assertEqual(runner.call_args_list[2].args[0],['/usr/bin/nodalix-updater','update','--json','--assets',str(path)])
    def test_corrupt_bridge_never_installs(self):
        with tempfile.TemporaryDirectory() as temp:
            path=Path(temp);data=self.fixture(path);(path/data['components'][0]['asset']).write_bytes(b'corrupt')
            runner=mock.Mock()
            with self.assertRaises(ValueError):BRIDGE.install_bridge(data,path,runner)
            runner.assert_not_called()
    def test_wrong_identity_never_installs(self):
        with tempfile.TemporaryDirectory() as temp:
            path=Path(temp);data=self.fixture(path)
            runner=mock.Mock(return_value=subprocess.CompletedProcess([],0,stdout='pkgname = other\npkgver = 0.3.0-1\n'))
            with self.assertRaises(ValueError):BRIDGE.install_bridge(data,path,runner)
            self.assertEqual(runner.call_count,1)

class CLIErrorTests(unittest.TestCase):
    def test_pending_reboot_is_json_error_not_traceback(self):
        import contextlib,io,sys
        with tempfile.TemporaryDirectory() as temp,mock.patch.object(UPDATER,'STATE_DIR',Path(temp)),mock.patch.object(UPDATER,'STATUS_PATH',Path(temp)/'status'),mock.patch.object(UPDATER,'current_version',return_value='0.3.0'),mock.patch.object(UPDATER,'load_config',return_value={}),mock.patch.object(UPDATER,'do_update',side_effect=UPDATER.BusyError('Reinicio obligatorio pendiente')),mock.patch.object(sys,'argv',['nodalix-updater','update','--json']):
            output=io.StringIO()
            with contextlib.redirect_stdout(output):code=UPDATER.main()
            self.assertEqual(code,2)
            self.assertIn('Reinicio obligatorio',json.loads(output.getvalue())['error'])
            self.assertEqual(json.loads((Path(temp)/'status').read_text())['status'],'update_busy')

class BridgePolicyTests(unittest.TestCase):
    def test_bridge_rejects_remote_unsigned_nodalix_kernel_even_with_an_old_client(self):
        import types
        client = types.SimpleNamespace(validate_manifest=mock.Mock(), current_version=lambda: '0.2.4',
                                       compare_versions=UPDATER.compare_versions)
        manifest = {'components': [{'package': 'linux-nodalix'}]}
        with mock.patch.object(BRIDGE.importlib.util,'spec_from_loader',return_value=types.SimpleNamespace(loader=mock.Mock())), mock.patch.object(BRIDGE.importlib.util,'module_from_spec',return_value=client):
            with self.assertRaisesRegex(ValueError, 'requiere un manifiesto firmado'):
                BRIDGE.verify_bridge_policy(b'{}', manifest, base='https://example.invalid/')

    def test_signature_refusal_prevents_bootstrap_install(self):
        import types,sys
        with tempfile.TemporaryDirectory() as temp:
            path=Path(temp);data=BridgeTests().fixture(path)
            (path/'nodalix-manifest.json').write_text(json.dumps(data))
            client=types.SimpleNamespace(validate_manifest=mock.Mock(),current_version=lambda:'0.2.4',compare_versions=UPDATER.compare_versions,load_config=lambda:{'require_signature':True},verify_manifest_signature=mock.Mock(side_effect=UPDATER.IntegrityError('manifest is not signed')))
            with mock.patch.object(BRIDGE.importlib.util,'spec_from_loader',return_value=types.SimpleNamespace(loader=mock.Mock())),mock.patch.object(BRIDGE.importlib.util,'module_from_spec',return_value=client),mock.patch.object(BRIDGE.os,'geteuid',return_value=0),mock.patch.object(BRIDGE,'install_bridge') as install,mock.patch.object(sys,'argv',['bridge','--assets',str(path)]):
                with self.assertRaises(UPDATER.IntegrityError):BRIDGE.main()
            install.assert_not_called();client.validate_manifest.assert_called_once_with(data)
    def test_bridge_refuses_downgrading_newer_installation(self):
        import types
        client=types.SimpleNamespace(validate_manifest=mock.Mock(),current_version=lambda:'0.4.0',compare_versions=UPDATER.compare_versions)
        with mock.patch.object(BRIDGE.importlib.util,'spec_from_loader',return_value=types.SimpleNamespace(loader=mock.Mock())),mock.patch.object(BRIDGE.importlib.util,'module_from_spec',return_value=client):
            with self.assertRaisesRegex(ValueError,'0.3.0'):BRIDGE.verify_bridge_policy(b'{}',{})

class UserMigrationTests(unittest.TestCase):
    def test_regular_user_overrides_backed_up_before_mask_and_migration_runs_once(self):
        import os
        with tempfile.TemporaryDirectory() as temp:
            root=Path(temp);commands=root/'bin';commands.mkdir()
            home=root/'home';units=home/'.config/systemd/user';units.mkdir(parents=True)
            unit=units/'nodalix-shell.service';unit.write_text('[Service]\nExecStart=personal-shell\n')
            for name in ('gsettings','nodalix-app-icons','nodalix-shell-symbols'):
                p=commands/name;p.write_text('#!/bin/sh\nexit 0\n');p.chmod(0o755)
            p=commands/'systemctl';p.write_text('''#!/usr/bin/python3
import os,sys
from pathlib import Path
with Path(os.environ['COMMAND_LOG']).open('a') as f:f.write(' '.join(sys.argv[1:])+'\\n')
if 'is-enabled' in sys.argv:
    if 'nodalix-wallpaper.service' in sys.argv:sys.exit(1)
    print('enabled')
if 'daemon-reload' in sys.argv and os.environ.get('SIMULATE_FAILED_RELOAD'):sys.exit(1)
if 'mask' in sys.argv:
    assert '--force' in sys.argv
    p=Path(os.environ['HOME'])/'.config/systemd/user/nodalix-shell.service'
    assert list((Path(os.environ['XDG_STATE_HOME'])/'nodalix/migrations').glob('gnome-first-*/user/nodalix-shell.service'))
    p.unlink();p.symlink_to('/dev/null')
''');p.chmod(0o755)
            log=root/'commands.log'
            env={**os.environ,'PATH':str(commands)+':'+os.environ['PATH'],'HOME':str(home),'XDG_CONFIG_HOME':str(home/'.config'),'XDG_STATE_HOME':str(root/'state'),'XDG_CURRENT_DESKTOP':'GNOME','GSETTINGS_BACKEND':'memory','COMMAND_LOG':str(log),'NODALIX_PREFERENCES_DIR':str(ROOT/'gnome/migration')}
            helper=ROOT/'gnome/migration/user-030.sh'
            failed = subprocess.run(['sh', str(helper)], capture_output=True,
                                    env={**env, 'SIMULATE_FAILED_RELOAD': '1'})
            self.assertNotEqual(failed.returncode, 0)
            self.assertIn('--user daemon-reload', log.read_text())
            self.assertFalse(list((root/'state/nodalix/migrations').glob('*.done')))
            log.write_text('')
            subprocess.run(['sh',str(helper)],env=env,check=True,capture_output=True)
            self.assertEqual(unit.readlink(),Path('/dev/null'))
            saved=list((root/'state/nodalix/migrations').glob('gnome-first-*/user/nodalix-shell.service'))
            self.assertEqual(saved[0].read_text(),'[Service]\nExecStart=personal-shell\n')
            before=log.read_text()
            calls = before.splitlines()
            self.assertEqual(calls.count('--user daemon-reload'), 1)
            for call in calls:
                if set(call.split()).intersection({'disable', 'mask'}):
                    self.assertIn('--no-reload', call.split())
                    self.assertLess(calls.index(call), calls.index('--user daemon-reload'))
            stopped = next(call.split() for call in calls if 'stop' in call.split())
            for name in ('nodalix-shell.service', 'nodalix-wallpaper.service',
                         'nodalix-localsend.service', 'nodalix-app-accent.path'):
                self.assertIn(name, stopped)
            record = saved[0].parents[1] / 'unit-states'
            self.assertEqual(record.read_text().splitlines(), [
                'nodalix-shell.service enabled',
                'nodalix-wallpaper.service unknown',
                'nodalix-app-accent.path enabled',
            ])
            subprocess.run(['sh',str(helper)],env=env,check=True,capture_output=True)
            self.assertEqual(log.read_text(),before)

class CandidateSafetyTests(unittest.TestCase):
    def test_malformed_local_manifest_is_a_structured_updater_error(self):
        with tempfile.TemporaryDirectory() as temp:
            path=Path(temp);(path/'nodalix-manifest.json').write_text('broken json')
            with self.assertRaises(UPDATER.ManifestError):UPDATER.candidate_info(path,{})
    def test_force_does_not_downgrade_unpublished_gnome_installation(self):
        import contextlib
        with tempfile.TemporaryDirectory() as temp,mock.patch.object(UPDATER,'REBOOT_REQUIRED_PATH',Path(temp)/'absent'),mock.patch.object(UPDATER.os,'geteuid',return_value=0),mock.patch.object(UPDATER,'current_version',return_value='0.3.0'),mock.patch.object(UPDATER,'update_lock',return_value=contextlib.nullcontext()),mock.patch.object(UPDATER,'set_status'),mock.patch.object(UPDATER,'release_info',return_value={'status':'up_to_date','_manifest':manifest(version='0.2.4')}),mock.patch.object(UPDATER,'prepare_gnome_dependencies') as dependencies,mock.patch.object(UPDATER,'run_pacman_transaction') as install:
            with self.assertRaises(UPDATER.ManifestError):UPDATER.do_update({},force=True)
        dependencies.assert_not_called();install.assert_not_called()

class IconPreferenceTests(unittest.TestCase):
    def test_symbol_migration_leaves_the_chosen_style_of_nodalix_alone(self):
        import os
        with tempfile.TemporaryDirectory() as temp:
            root=Path(temp);commands=root/'bin';commands.mkdir();log=root/'set.log'
            p=commands/'gsettings';p.write_text(f"#!/bin/sh\nif [ \"$1\" = get ]; then echo \"'Nodalix-Icons-Flat'\"; else echo \"$@\" >> '{log}'; fi\n");p.chmod(0o755)
            installed=root/'data/icons/Nodalix-Icons';installed.mkdir(parents=True);(installed/'index.theme').write_text('[Icon Theme]\n')
            env={**os.environ,'PATH':str(commands)+':'+os.environ['PATH'],'XDG_DATA_HOME':str(root/'data')}
            subprocess.run(['/usr/bin/python3',str(ROOT/'gnome/session/nodalix-shell-symbols')],env=env,check=True,capture_output=True)
            self.assertFalse(log.exists())
            self.assertFalse((root/'data/icons/Nodalix-Adwaita-Symbols').exists())
    def test_symbol_migration_keeps_existing_application_theme(self):
        import os,configparser,shutil
        with tempfile.TemporaryDirectory() as temp:
            root=Path(temp);commands=root/'bin';commands.mkdir()
            p=commands/'gsettings';p.write_text("#!/bin/sh\nif [ \"$1\" = get ]; then printf \"'%s'\\n\" \"${NODALIX_TEST_ICON_THEME:-MyApps}\"; fi\n");p.chmod(0o755)
            for name in ('gtk4-update-icon-cache','gtk-update-icon-cache'):
                p=commands/name;p.write_text('#!/bin/sh\nexit 0\n');p.chmod(0o755)
            env={**os.environ,'PATH':str(commands)+':'+os.environ['PATH'],'XDG_DATA_HOME':str(root/'data')}
            subprocess.run(['/usr/bin/python3',str(ROOT/'gnome/session/nodalix-shell-symbols')],env=env,check=True,capture_output=True)
            theme=root/'data/icons/Nodalix-Adwaita-Symbols';values=configparser.ConfigParser();values.read(theme/'index.theme')
            self.assertEqual(values['Icon Theme']['Inherits'],'MyApps,hicolor')
            for panel in ('accessibility','keyboard','display','bluetooth'):
                self.assertTrue((theme/f'symbolic/settings/org.gnome.Settings-{panel}-symbolic.svg').is_file())
            upstream=Path('/usr/share/icons/Adwaita/symbolic/ui')
            if upstream.is_dir():
                self.assertIn('symbolic/window-controls',values['Icon Theme']['Directories'].split(','))
                for role in ('minimize','maximize','restore','close'):
                    name=f'window-{role}-symbolic.svg'
                    self.assertEqual((theme/'symbolic/window-controls'/name).resolve(),upstream/name)
            index=theme/'index.theme'
            old=index.read_bytes()
            subprocess.run(['/usr/bin/python3',str(ROOT/'gnome/session/nodalix-shell-symbols'),'--refresh-window-controls'],
                           env=env,check=True,capture_output=True)
            self.assertEqual(index.read_bytes(),old)
            if upstream.is_dir():
                # Earlier overlays can contain real directories with user assets.
                actions=theme/'symbolic/actions'
                actions.unlink()
                actions.mkdir()
                marker=actions/'personal.svg'
                marker.write_text('user asset')
                shutil.rmtree(theme/'symbolic/window-controls')
                index.write_text(old.decode().split('[symbolic/window-controls]')[0].replace(',symbolic/window-controls',''))
                env['NODALIX_TEST_ICON_THEME']='Nodalix-Adwaita-Symbols'
                command=['/usr/bin/python3',str(ROOT/'gnome/session/nodalix-shell-symbols'),'--refresh-window-controls']
                subprocess.run(command,env=env,check=True,capture_output=True)
                updated=index.read_bytes()
                subprocess.run(command,env=env,check=True,capture_output=True)
                self.assertEqual(index.read_bytes(),updated)
                self.assertIn(b'Inherits=MyApps,hicolor',updated)
                self.assertIn(b'[symbolic/window-controls]',updated)
                self.assertEqual(marker.read_text(),'user asset')

class RetirementTests(unittest.TestCase):
    def test_removes_old_desktop_with_normal_dependency_checks(self):
        results=[subprocess.CompletedProcess([],0,stdout='hyprland\nhyprutils\nquickshell\nlinux\nnautilus\n'),subprocess.CompletedProcess([],0,stdout='removed')]
        with mock.patch.object(UPDATER.subprocess,'run',side_effect=results) as run,mock.patch.object(UPDATER,'atomic_text'):
            UPDATER.retire_legacy_desktop()
        self.assertEqual(run.call_args.args[0],['pacman','-Rns','--noconfirm','hyprland','hyprutils','quickshell'])
    def test_removal_failure_does_not_claim_complete(self):
        results=[subprocess.CompletedProcess([],0,stdout='hyprland\n'),subprocess.CompletedProcess([],1,stdout='dependency conflict')]
        with mock.patch.object(UPDATER.subprocess,'run',side_effect=results),mock.patch.object(UPDATER,'atomic_text'):
            with self.assertRaises(UPDATER.PackageTransactionError):UPDATER.retire_legacy_desktop()
    def test_prelogin_archives_config_and_shadowing_extensions(self):
        with tempfile.TemporaryDirectory() as temp:
            root=Path(temp);(root/'etc').mkdir()
            (root/'etc/passwd').write_text('migration:x:1000:1000::/home/migration:/bin/bash\n')
            profile=root/'usr/share/nodalix/gnome-extensions.json';profile.parent.mkdir(parents=True);profile.write_text('["bundled@test"]')
            home=root/'home/migration';config=home/'.config/hypr';config.mkdir(parents=True);(config/'hyprland.conf').write_text('personal')
            ext=home/'.local/share/gnome-shell/extensions/bundled@test';ext.mkdir(parents=True);(ext/'extension.js').write_text('old module')
            SYSTEM.migrate(root,mock.Mock())
            saved=root/'var/lib/nodalix-updater/migrations/gnome-0.3.0/files'
            self.assertFalse(config.exists());self.assertTrue(ext.exists())
            self.assertEqual((saved/config.relative_to(root)/'hyprland.conf').read_text(),'personal')
            self.assertEqual((ext/'extension.js').read_text(),'old module')

class InstallerOverlayTests(unittest.TestCase):
    def test_control_center_overlay_rejects_links_before_writing(self):
        with tempfile.TemporaryDirectory() as temp:
            outside = Path(temp) / 'outside'
            outside.write_text('leave this file alone')
            tree = Path(temp) / 'control-center'
            panel = tree / 'panels/system'
            panel.mkdir(parents=True)
            (tree / 'meson.build').write_text("project('gnome-control-center', version : '51.0')\n")
            (panel / 'cc-system-panel.c').symlink_to(outside)
            result = subprocess.run(['/usr/bin/python3', str(ROOT / 'gnome/control-center/apply.py')],
                                    cwd=tree, capture_output=True, text=True)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn('Unsafe Control Center overlay path', result.stderr)
            self.assertEqual(outside.read_text(), 'leave this file alone')
            self.assertFalse((panel / 'cc-nodalix-pages.c').exists())

    def test_only_verified_unowned_session_is_retired(self):
        original=subprocess.check_output(['git','show','0.2.4:iso/overlay/usr/share/wayland-sessions/nodalix.desktop'],cwd=ROOT)
        for owned,content,removed in [(None,original,True),('custom',original,False),(None,b'custom session',False)]:
            with self.subTest(owned=owned,content=content),tempfile.TemporaryDirectory() as temp:
                root=Path(temp);p=root/'usr/share/wayland-sessions/nodalix.desktop';p.parent.mkdir(parents=True);p.write_bytes(content)
                state=root/'state'
                with mock.patch.object(UPDATER,'STATE_DIR',state),mock.patch.object(UPDATER,'package_metadata',return_value={'pkgname':['nodalix-gnome']}):
                    UPDATER.retire_installer_session(['candidate'],root=root,owner_lookup=lambda p:owned)
                self.assertEqual(p.exists(),not removed)
                if removed:self.assertEqual((state/'migrations/gnome-0.3.0/files/usr/share/wayland-sessions/nodalix.desktop').read_bytes(),original)
    def test_system_retires_installer_wrapper_and_skels(self):
        with tempfile.TemporaryDirectory() as temp:
            root=Path(temp)
            wrapper=root/'usr/local/bin/nodalix-session';wrapper.parent.mkdir(parents=True);wrapper.write_bytes(subprocess.check_output(['git','show','0.2.4:iso/overlay/usr/local/bin/nodalix-session'],cwd=ROOT))
            metadata=root/'usr/lib/nodalix-updater/legacy-installer-0.2.4.json';metadata.parent.mkdir(parents=True);metadata.write_bytes((ROOT/'updater/legacy-installer-0.2.4.json').read_bytes())
            for path in ('etc/skel/.config/hypr/hyprland.lua','etc/xdg/nodalix/hyprland.lua'):
                p=root/path;p.parent.mkdir(parents=True,exist_ok=True);p.write_text('old configuration')
            SYSTEM.migrate(root,mock.Mock())
            self.assertEqual(wrapper.readlink(),Path('/usr/lib/nodalix/nodalix-gnome-session'))
            for path in ('etc/skel/.config/hypr/hyprland.lua','etc/xdg/nodalix/hyprland.lua'):
                self.assertFalse((root/path).exists())
                self.assertEqual((root/'var/lib/nodalix-updater/migrations/gnome-0.3.0/files'/path).read_text(),'old configuration')
