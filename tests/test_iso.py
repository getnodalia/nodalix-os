import json
import re
import runpy
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
policy = runpy.run_path(str(ROOT / 'iso/installer/finish-hardware.py'))['hardware_policy']
safe_package_filename = runpy.run_path(str(ROOT / 'tools/build-iso.py'))['safe_package_filename']


class IsoPolicyTests(unittest.TestCase):
    def test_iso_accepts_only_the_managed_kernel_archive(self):
        name = 'linux-nodalix-7.3.1-1-x86_64.pkg.tar.zst'
        self.assertTrue(safe_package_filename('linux-nodalix', name))
        self.assertTrue(safe_package_filename('nodalix-gnome', 'nodalix-gnome-0.5.0-1-any.pkg.tar.zst'))
        for invalid in (f'../{name}', f'{name}.sig', name.replace('x86_64', 'any'),
                        name.replace('linux-nodalix', 'linux-cachyos')):
            with self.subTest(invalid=invalid):
                self.assertFalse(safe_package_filename('linux-nodalix', invalid))
        self.assertFalse(safe_package_filename('linux', name))

    def test_vm_never_inherits_hosts_optimized_kernel(self):
        profile = {'tier': 'znver4', 'kernel': 'linux-cachyos', 'reason': 'Zen 4'}
        result = policy(profile, True)
        self.assertEqual(result['kernel'], 'linux')
        self.assertFalse(result['optimized'])

    def test_legacy_cpu_uses_compatible_kernel(self):
        profile = {'tier': 'x86-64', 'kernel': 'linux-cachyos', 'reason': 'generic'}
        self.assertEqual(policy(profile, False)['kernel'], 'linux')

    def test_supported_physical_handheld_retains_its_kernel(self):
        profile = {'tier': 'x86-64-v3', 'kernel': 'linux-cachyos-deckify', 'reason': 'handheld'}
        self.assertEqual(policy(profile, False)['kernel'], 'linux-cachyos-deckify')

    def test_nodalix_kernel_supersedes_architecture_profile(self):
        profile = {'tier': 'znver4', 'kernel': 'linux-cachyos', 'reason': 'Zen 4'}
        self.assertEqual(policy(profile, False, managed_kernel=True),
                         {'optimized': False, 'kernel': 'linux-nodalix', 'reason': 'Nodalix release kernel'})

    def test_live_root_carries_the_release_identity(self):
        # The live Updates page read "No disponible" without this file.
        build = runpy.run_path(str(ROOT / 'tools/build-iso.py'))
        identity = build['release_identity']
        self.assertEqual(identity('0.6.0'),
            'NAME="Nodalix"\nVERSION="0.6.0"\nVERSION_ID="0.6.0"\nCHANNEL="stable"\n')
        self.assertIn('CHANNEL="beta"', identity('0.6.0-beta.1'))
        source = (ROOT / 'tools/build-iso.py').read_text(encoding='utf-8')
        self.assertIn('(root / "etc/nodalix-release").write_text(', source)
        recipe = (ROOT / 'packaging/nodalix-release/PKGBUILD').read_text(encoding='utf-8')
        self.assertIn("printf 'NAME=\"Nodalix\"\\nVERSION=\"%s\"\\nVERSION_ID=\"%s\"\\nCHANNEL=\"%s\"\\n'", recipe)

    def test_release_definition_matches_actual_package_recipes(self):
        import sys
        sys.path.insert(0, str(ROOT / 'tools'))
        from versioning import to_pkgver
        definition = json.loads((ROOT / 'release/components.json').read_text())
        recipes = {}
        for recipe in (ROOT / 'packaging').glob('*/PKGBUILD'):
            text = recipe.read_text()
            split = re.search(r'^pkgname=\(([^)]*)\)', text, re.M)
            for name in (split[1].split() if split else [recipe.parent.name]):
                recipes[name] = text
        for component in definition['components']:
            # A split package (nodalix-native-apps) builds several components from one recipe.
            text = recipes[component['package']]
            actual = re.search(r'^pkgver=(.+)$', text, re.M)[1].strip('\"\'')
            self.assertEqual(actual, to_pkgver(component['version']), component['package'])

    def test_new_user_provision_without_legacy_skeleton(self):
        import sys,types,tempfile
        from unittest import mock
        module=types.ModuleType('archinstall.default_profiles.profile')
        module.DisplayServerType=types.SimpleNamespace(Wayland='wayland')
        module.ProfileType=types.SimpleNamespace(DesktopEnv='desktop')
        module.Profile=object
        modules={name:types.ModuleType(name) for name in ('archinstall','archinstall.default_profiles')}
        modules['archinstall.default_profiles.profile']=module
        with mock.patch.dict(sys.modules,modules):
            profile=runpy.run_path(str(ROOT/'iso/installer/nodalix_profile.py'))
        cls=profile['NodalixProfile']
        with tempfile.TemporaryDirectory() as temp,mock.patch('subprocess.run') as command:
            target=Path(temp)
            cls.provision(object.__new__(cls),types.SimpleNamespace(target=target),[types.SimpleNamespace(username='fresh')])
            self.assertTrue((target/'home/fresh/.config').is_dir())
            self.assertTrue((target/'home/fresh/.local').is_dir())
            command.assert_called_once()

    def test_graphical_setup_and_terminal_fallback(self):
        builder = (ROOT / 'tools/build-iso.py').read_text(encoding='utf-8')
        self.assertIn('Exec=nodalix-settings --install', builder)
        self.assertIn('etc/xdg/autostart', builder)
        self.assertIn('[Desktop Action Terminal]', builder)
        self.assertIn('"nodalix-fonts"', builder)
        self.assertLess(builder.index('Exec=nodalix-settings --install'),
                        builder.index('[Desktop Action Terminal]'))

    def installer_choices(self, *args):
        import sys
        from unittest import mock

        entry = str(ROOT / 'iso/installer/nodalix-install')
        with mock.patch.object(sys, 'argv', [entry, *args]), \
                mock.patch('os.geteuid', return_value=0), \
                mock.patch.object(Path, 'exists', return_value=True), \
                mock.patch.object(Path, 'is_file', return_value=True), \
                mock.patch.object(Path, 'read_text', return_value='0.8.0'), \
                mock.patch.object(Path, 'write_text') as write, \
                mock.patch('builtins.input', return_value=''), \
                mock.patch('subprocess.run') as probe, \
                mock.patch('os.execvp') as launch:
            probe.return_value.stdout = ''
            runpy.run_path(entry)
            launch.assert_called_once_with('archinstall', [
                'archinstall', '--config', '/run/nodalix-install.json'])
            write.assert_called_once()
            return json.loads(write.call_args.args[0])

    def test_setup_only_prefills_regional_preferences(self):
        defaults = self.installer_choices()
        answer = self.installer_choices('--regional', 'en_US', 'es', 'Atlantic/Canary')
        self.assertEqual(answer.pop('locale_config'), {
            'sys_lang': 'en_US', 'kb_layout': 'es', 'sys_enc': 'UTF-8'})
        self.assertEqual(answer.pop('timezone'), 'Atlantic/Canary')
        self.assertEqual(answer, defaults)

    def test_hostname_prefills_only_the_machine_name(self):
        args = ('--regional', 'es_ES', 'es', 'Europe/Madrid')
        defaults = self.installer_choices(*args)
        self.assertEqual(defaults['hostname'], 'nodalix')
        for name in ('n', 'torre-2', 'a' * 63):
            with self.subTest(name=name):
                settings = self.installer_choices(*args, '--hostname', name)
                self.assertEqual(settings, dict(defaults, hostname=name))

    def test_setup_rejects_malformed_names_and_extra_flags(self):
        args = ('--regional', 'es_ES', 'es', 'UTC')
        for name in ('', '0', '-a', 'a-', 'a' * 64, 'A', 'ñ', 'a b', 'a\nb',
                     'a/b', 'a.b', '--silent', 'a;exit', 'n\n'):
            with self.subTest(name=name), self.assertRaises(SystemExit):
                self.installer_choices(*args, '--hostname', name)
        for extra in [('--hostname',), ('--disk', 'sda'),
                      ('--hostname', 'nodalix', '--silent')]:
            with self.subTest(extra=extra), self.assertRaises(SystemExit):
                self.installer_choices(*args, *extra)

    def test_setup_rejects_unknown_or_incomplete_arguments(self):
        for args in [('--regional',), ('--regional', 'es_ES', 'es', '/tmp/tz'),
                     ('--regional', 'es_ES', 'es', 'UTC', '--silent'),
                     ('--config', 'en_US', 'us', 'UTC')]:
            with self.subTest(args=args), self.assertRaises(SystemExit):
                self.installer_choices(*args)
