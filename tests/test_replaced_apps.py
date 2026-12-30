"""GNOME apps with a Nodalix replacement leave new and existing installs, without breaking either."""
import os
import runpy
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / 'gnome/migration/retire_replaced_apps.py'
NEW = {'nodalix-calculator', 'nodalix-editor', 'nodalix-terminal', 'nodalix-vista',
       'nodalix-calendar', 'nodalix-maps', 'nodalix-weather'}


class Pacman:
    """Answers `pacman -Qq` and records removals; `needed` packages are refused, as ALPM does."""

    def __init__(self, installed, needed=()):
        self.installed = set(installed)
        self.needed = set(needed)
        self.removals = []

    def __call__(self, command, **_kwargs):
        if command == ['pacman', '-Qq']:
            return subprocess.CompletedProcess(command, 0, '\n'.join(sorted(self.installed)) + '\n', '')
        self.removals.append(command)
        package = command[-1]
        if package in self.needed:
            return subprocess.CompletedProcess(command, 1, '', f'breaks dependency {package}\n')
        self.installed.discard(package)
        return subprocess.CompletedProcess(command, 0, '', '')


class RetireReplacedAppsTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        module = runpy.run_path(str(SCRIPT))
        cls.retire = staticmethod(module['retire'])
        cls.replaced = module['REPLACED']
        cls.marker = module['MARKER']

    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)

    def test_only_replaced_apps_are_removed_one_at_a_time_without_cascading(self):
        pacman = Pacman(NEW | {'gnome-calculator', 'papers', 'gnome-contacts', 'kitty'})
        self.assertTrue(self.retire(self.root, pacman))
        self.assertEqual(pacman.removals, [['pacman', '-R', '--noconfirm', 'gnome-calculator'],
                                           ['pacman', '-R', '--noconfirm', 'papers']])
        self.assertLessEqual({'gnome-contacts', 'kitty'}, pacman.installed)

    def test_gnome_calendar_and_maps_go_once_ours_are_there(self):
        pacman = Pacman(NEW | {'gnome-calendar', 'gnome-maps'})
        self.retire(self.root, pacman)
        self.assertFalse(pacman.installed & {'gnome-calendar', 'gnome-maps'})
        shipped = (ROOT / 'iso/installer/packages.txt').read_text().split()
        session = (ROOT / 'packaging/nodalix-gnome/PKGBUILD').read_text()
        for gnome in ('gnome-calendar', 'gnome-maps'):
            self.assertNotIn(gnome, shipped)
            self.assertNotIn(gnome + ':', session)

    def test_weather_is_native_on_clean_installs_and_keeps_old_locations_on_upgrades(self):
        # A previous installation is still usable in the legacy session.
        pacman = Pacman(NEW | {'gnome-weather'})
        self.retire(self.root, pacman)
        self.assertIn('gnome-weather', pacman.installed)
        packages = (ROOT / 'iso/installer/packages.txt').read_text().split()
        self.assertNotIn('gnome-weather', packages)
        self.assertIn('nodalix-weather', packages)
        session = (ROOT / 'packaging/nodalix-gnome/PKGBUILD').read_text()
        self.assertNotIn('gnome-weather:', session)
        self.assertIn('"nodalix-weather"', session)
        self.assertIn('weather-panel', (ROOT / 'packaging/nodalix-native-apps/PKGBUILD').read_text())
        self.assertIn('os.nodalix.Weather.desktop', (ROOT / 'gnome/nodalix-shell/panel.js').read_text())

    def test_the_second_monitor_calendar_knows_nodalix_calendar(self):
        source = (ROOT / 'gnome/extensions/multi-monitors-bar@frederykabryan/mmcalendar.js').read_text()
        self.assertIn("lookup_app('os.nodalix.Calendar.desktop')", source)

    def test_ghostty_goes_once_nodalix_terminal_is_there(self):
        without = Pacman({'ghostty'})
        self.retire(self.root, without)
        self.assertEqual(without.removals, [])
        (self.root / self.marker).unlink()
        pacman = Pacman(NEW | {'ghostty'})
        self.retire(self.root, pacman)
        self.assertNotIn('ghostty', pacman.installed)

    def test_nodalix_no_longer_ships_ghostty(self):
        session = (ROOT / 'packaging/nodalix-gnome/PKGBUILD').read_text()
        self.assertNotIn('"ghostty"', session)
        self.assertNotIn('ghostty', (ROOT / 'iso/installer/packages.txt').read_text().split())

    def test_the_previewer_goes_before_the_viewer_library_it_uses(self):
        pacman = Pacman(NEW | {'papers', 'sushi'})
        self.retire(self.root, pacman)
        self.assertEqual([command[-1] for command in pacman.removals], ['sushi', 'papers'])

    def test_the_live_installer_opens_in_nodalix_terminal(self):
        builder = (ROOT / 'tools/build-iso.py').read_text()
        self.assertIn('Exec=nodalix-terminal --title=Install-Nodalix -- sudo /usr/local/bin/nodalix-install', builder)
        self.assertNotIn('kgx', builder)

    def test_an_app_something_still_needs_is_kept_and_the_rest_go(self):
        pacman = Pacman(NEW | {'papers', 'showtime'}, needed={'papers'})
        self.assertTrue(self.retire(self.root, pacman))
        self.assertEqual(pacman.installed & {'papers', 'showtime'}, {'papers'})
        self.assertIn('papers: kept', (self.root / self.marker).read_text())

    def test_it_happens_once_so_reinstalling_an_app_keeps_it(self):
        self.retire(self.root, Pacman(NEW | {'loupe'}))
        later = Pacman(NEW | {'loupe'})
        self.assertTrue(self.retire(self.root, later))
        self.assertEqual(later.removals, [])

    def test_it_waits_while_pacman_is_busy(self):
        lock = self.root / 'var/lib/pacman/db.lck'
        lock.parent.mkdir(parents=True)
        lock.touch()
        pacman = Pacman(NEW | {'loupe'})
        self.assertFalse(self.retire(self.root, pacman))
        self.assertEqual(pacman.removals, [])
        self.assertFalse((self.root / self.marker).exists())

    def test_an_app_stays_until_its_replacement_is_installed(self):
        pacman = Pacman({'gnome-calculator'})
        self.retire(self.root, pacman)
        self.assertEqual(pacman.removals, [])

    def test_new_installs_do_not_ship_the_replaced_apps(self):
        listed = set((ROOT / 'iso/installer/packages.txt').read_text().split())
        package = (ROOT / 'packaging/nodalix-gnome/PKGBUILD').read_text()
        optional = next(line for line in package.splitlines() if line.startswith('optdepends='))
        for app in self.replaced:
            with self.subTest(app=app):
                self.assertNotIn(app, listed)
                self.assertNotIn(f'"{app}:', optional)

    def test_existing_installs_run_it_at_boot(self):
        package = (ROOT / 'packaging/nodalix-gnome/PKGBUILD').read_text()
        self.assertIn('"$pkgdir/usr/lib/nodalix/retire-replaced-apps"', package)
        self.assertIn('usr/lib/systemd/system/multi-user.target.wants/nodalix-retire-replaced-apps.service',
                      package)
        unit = (ROOT / 'gnome/migration/nodalix-retire-replaced-apps.service').read_text()
        self.assertIn('ExecStart=/usr/lib/nodalix/retire-replaced-apps\n', unit)
        self.assertIn(f'ConditionPathExists=!/{self.marker}\n', unit)


class PdfThumbnailTests(unittest.TestCase):
    """Papers drew the PDF thumbnails; Vista's package takes that over."""

    def test_the_picture_lands_exactly_where_the_file_manager_asked(self):
        with tempfile.TemporaryDirectory() as directory:
            folder = Path(directory)
            tool = folder / 'pdftocairo'
            # Like the real one with -singlefile: it adds ".png" to the name it is given.
            tool.write_text('#!/bin/sh\nfor last; do :; done\nprintf picture > "$last.png"\n')
            tool.chmod(0o700)
            output = folder / 'thumbnail.png'
            subprocess.run(['/bin/sh', str(ROOT / 'apps/vista/data/pdf-thumbnail'), '256',
                            str(folder / 'a b.pdf'), str(output)], check=True,
                           env={**os.environ, 'PATH': f'{folder}:{os.environ["PATH"]}'})
            self.assertEqual(output.read_text(), 'picture')
            self.assertEqual(sorted(p.name for p in folder.iterdir()), ['pdftocairo', 'thumbnail.png'])


if __name__ == '__main__':
    unittest.main()
