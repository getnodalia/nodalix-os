"""Nodalix Terminal is the default terminal, without overriding a choice the person made."""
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
            str(ROOT / 'gnome/migration/user-040.py'))['adopt_nodalix_terminal'])

    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.config = Path(temporary.name) / 'config'
        self.state = Path(temporary.name) / 'state'
        self.state.mkdir()
        self.list = self.config / 'xdg-terminals.list'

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
        self.adopt(lambda config: self.choose(), self.config, self.state)
        self.assertEqual(self.list.read_text(), NODALIX)
        self.write(GHOSTTY)
        self.adopt(lambda config: self.choose(), self.config, self.state)
        self.assertEqual(self.list.read_text(), GHOSTTY)

    def test_an_upgrade_without_the_terminal_retries_at_the_next_login(self):
        self.write(GHOSTTY)
        self.adopt(lambda config: self.choose(installed=False), self.config, self.state)
        self.adopt(lambda config: self.choose(), self.config, self.state)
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

if __name__ == '__main__':
    unittest.main()
