"""Nodalix apps are the defaults, without overriding the person's choices."""
import os
import runpy
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
NODALIX = 'os.nodalix.Terminal.desktop\n'
GHOSTTY = 'com.mitchellh.ghostty.desktop\n'


class DefaultTerminalTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.prefer = staticmethod(runpy.run_path(
            str(ROOT / 'gnome/migration/user_preferences.py'))['prefer_nodalix_terminal'])
        cls.adopt = staticmethod(runpy.run_path(
            str(ROOT / 'gnome/migration/user-040.py'))['adopt_once'])

    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.config = Path(temporary.name) / 'config'
        self.state = Path(temporary.name) / 'state'
        self.state.mkdir()
        self.list = self.config / 'xdg-terminals.list'
        self.marker = self.state / 'terminal.done'

    def choose(self, installed=True):
        return self.prefer(self.config, available=lambda desktop: installed)

    def write(self, text):
        self.config.mkdir(exist_ok=True)
        self.list.write_text(text)

    def test_a_new_account_gets_nodalix_terminal(self):
        self.assertTrue(self.choose())
        self.assertEqual(self.list.read_text(), NODALIX)

    def test_the_ghostty_default_nodalix_wrote_is_replaced(self):
        self.write(GHOSTTY)
        self.assertTrue(self.choose())
        self.assertEqual(self.list.read_text(), NODALIX)

    def test_a_list_the_person_wrote_is_kept(self):
        for chosen in ('kitty.desktop\n', GHOSTTY + 'kitty.desktop\n', '# mine\n' + GHOSTTY,
                       'com.mitchellh.ghostty.desktop', ''):
            with self.subTest(chosen=chosen):
                self.write(chosen)
                self.assertTrue(self.choose())
                self.assertEqual(self.list.read_text(), chosen)

    def test_a_linked_list_is_left_alone(self):
        self.config.mkdir()
        dotfile = self.config / 'dotfiles-terminals'
        dotfile.write_text(GHOSTTY)
        self.list.symlink_to(dotfile)
        self.assertTrue(self.choose())
        self.assertTrue(self.list.is_symlink())
        self.assertEqual(dotfile.read_text(), GHOSTTY)

    def test_nothing_changes_while_the_terminal_is_not_installed(self):
        self.write(GHOSTTY)
        self.assertFalse(self.choose(installed=False))
        self.assertEqual(self.list.read_text(), GHOSTTY)

    def test_an_upgrade_switches_once_so_a_later_choice_stays(self):
        self.write(GHOSTTY)
        self.adopt(self.marker, self.choose)
        self.assertEqual(self.list.read_text(), NODALIX)
        self.write(GHOSTTY)
        self.adopt(self.marker, self.choose)
        self.assertEqual(self.list.read_text(), GHOSTTY)

    def test_an_upgrade_without_the_terminal_retries_at_the_next_login(self):
        self.write(GHOSTTY)
        self.adopt(self.marker, lambda: self.choose(installed=False))
        self.adopt(self.marker, self.choose)
        self.assertEqual(self.list.read_text(), NODALIX)

    def test_first_login_lists_nodalix_terminal(self):
        applications = self.config.parent / 'data/applications'
        applications.mkdir(parents=True)
        (applications / 'os.nodalix.Terminal.desktop').write_text(
            '[Desktop Entry]\nType=Application\nName=Terminal\nExec=true\n')
        script = (f'import sys\nsys.path.insert(0, {str(ROOT / "gnome/migration")!r})\n'
                  'from user_preferences import apply_preferences\napply_preferences()\n')
        subprocess.run(['/usr/bin/python3', '-c', script], check=True, capture_output=True, timeout=30,
                       env={**os.environ, 'GSETTINGS_BACKEND': 'memory', 'HOME': str(self.config.parent),
                            'XDG_CONFIG_HOME': str(self.config), 'XDG_STATE_HOME': str(self.state),
                            'XDG_DATA_HOME': str(applications.parent)})
        self.assertEqual(self.list.read_text(), NODALIX)

class CalculatorKeyTests(unittest.TestCase):
    """The keyboard's calculator key is GNOME's to launch unless a session says otherwise."""

    def run_preferences(self, before='', installed=True):
        script = f'''import sys
sys.path.insert(0, {str(ROOT / "gnome/migration")!r})
from user_preferences import prefer_nodalix_calculator
from gi.repository import Gio
keys = 'org.gnome.settings-daemon.plugins.media-keys'
media = Gio.Settings.new(keys)
path = '/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/nodalix-calculator/'
custom = Gio.Settings.new_with_path(keys + '.custom-keybinding', path)
{before}
done = prefer_nodalix_calculator(available=lambda desktop: {installed})
done = prefer_nodalix_calculator(available=lambda desktop: {installed})
print(done, media.get_strv('calculator-static'), path in media.get_strv('custom-keybindings'),
      custom.get_string('command'), custom.get_string('binding'),
      len(media.get_strv('custom-keybindings')), sep='|')
'''
        with tempfile.TemporaryDirectory() as home:
            result = subprocess.run(['/usr/bin/python3', '-c', script], check=True, capture_output=True,
                                    text=True, timeout=30,
                                    env={**os.environ, 'GSETTINGS_BACKEND': 'memory', 'HOME': home})
        return result.stdout.strip().split('|')

    def test_the_calculator_key_opens_nodalix_calculator(self):
        self.assertEqual(self.run_preferences(),
                         ['True', "['']", 'True', 'nodalix-calculator', 'XF86Calculator', '1'])

    def test_a_key_the_person_changed_is_kept(self):
        done, static, listed, *_ = self.run_preferences("media.set_strv('calculator-static', ['<Super>k'])")
        self.assertEqual((done, static, listed), ('True', "['<Super>k']", 'False'))

    def test_nothing_changes_while_the_calculator_is_not_installed(self):
        done, static, listed, *_ = self.run_preferences(installed=False)
        self.assertEqual((done, static, listed), ('False', "['XF86Calculator']", 'False'))

class PrintKeyTests(unittest.TestCase):
    """Print opens Nodalix Screenshot; Super+Shift+4 stays with the desktop's own picker."""

    def run_preferences(self, before='', installed=True):
        script = f'''import sys
sys.path.insert(0, {str(ROOT / "gnome/migration")!r})
from user_preferences import prefer_nodalix_screenshot
from gi.repository import Gio
keys = 'org.gnome.settings-daemon.plugins.media-keys'
media = Gio.Settings.new(keys)
shell = Gio.Settings.new('org.gnome.shell.keybindings')
base = '/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/'
custom = Gio.Settings.new_with_path(keys + '.custom-keybinding', base + 'nodalix-screenshot/')
{before}
done = prefer_nodalix_screenshot(available=lambda desktop: {installed})
done = prefer_nodalix_screenshot(available=lambda desktop: {installed})
print(done, shell.get_strv('show-screenshot-ui'), base + 'nodalix-screenshot/' in media.get_strv('custom-keybindings'),
      custom.get_string('command'), custom.get_string('binding'), sep='|')
'''
        with tempfile.TemporaryDirectory() as home:
            result = subprocess.run(['/usr/bin/python3', '-c', script], check=True, capture_output=True,
                                    text=True, timeout=30,
                                    env={**os.environ, 'GSETTINGS_BACKEND': 'memory', 'HOME': home})
        return result.stdout.strip().split('|')

    def test_print_moves_from_the_desktop_to_nodalix_screenshot(self):
        for before in ('', "shell.set_strv('show-screenshot-ui', ['<Super><Shift>4', 'Print'])",
                       "shell.set_strv('show-screenshot-ui', ['<Super><Shift>4'])"):
            with self.subTest(before=before):
                done, shell, listed, command, binding = self.run_preferences(before)
                self.assertEqual((done, listed, command, binding),
                                 ('True', 'True', 'nodalix-screenshot --area', 'Print'))
                self.assertNotIn('Print', shell)

    def test_a_print_binding_the_person_made_is_kept(self):
        done, shell, listed, *_ = self.run_preferences(
            "shell.set_strv('show-screenshot-ui', ['Print', '<Alt>s'])")
        self.assertEqual((done, shell, listed), ('True', "['Print', '<Alt>s']", 'False'))

    def test_a_custom_shortcut_on_print_is_kept(self):
        done, shell, listed, *_ = self.run_preferences(
            "mine = Gio.Settings.new_with_path(keys + '.custom-keybinding', base + 'mine/')\n"
            "mine.set_string('binding', 'Print')\n"
            "media.set_strv('custom-keybindings', [base + 'mine/'])")
        self.assertEqual((done, shell, listed), ('True', "['Print']", 'False'))

    def test_nothing_changes_while_the_app_is_not_installed(self):
        done, shell, listed, *_ = self.run_preferences(installed=False)
        self.assertEqual((done, shell, listed), ('False', "['Print']", 'False'))

    def test_new_accounts_do_not_start_with_print_on_the_desktop(self):
        override = (ROOT / 'gnome/session/90-nodalix.gschema.override').read_text()
        self.assertIn("show-screenshot-ui=['<Super><Shift>4']\n", override)

if __name__ == '__main__':
    unittest.main()
