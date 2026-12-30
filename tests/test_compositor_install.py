import configparser
import os
import pathlib
import subprocess
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]
ENGINE = ROOT / 'compositor'


def programs():
    """Every program the workspace builds that the session needs."""
    names = ['nodalix-compositor']
    names += sorted(p.name for p in (ENGINE / 'nodalix-shell/src/bin').iterdir() if p.is_dir())
    return names


class CompositorInstallTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.temp = pathlib.Path(temp.name)
        self.built = self.temp / 'built'
        self.root = self.temp / 'root'
        self.built.mkdir()
        for name in programs():
            (self.built / name).write_text('program\n')

    def install(self, *arguments):
        environment = dict(os.environ, DESTDIR=str(self.root), BUILT=str(self.built))
        return subprocess.run(
            ['sh', str(ENGINE / 'install.sh'), *arguments],
            env=environment, capture_output=True, text=True)

    def files(self):
        return sorted(str(p.relative_to(self.root)) for p in self.root.rglob('*') if p.is_file())

    def test_it_adds_a_session_beside_the_others_and_takes_it_away_again(self):
        other = self.root / 'usr/share/wayland-sessions/nodalix.desktop'
        other.parent.mkdir(parents=True)
        other.write_text('the GNOME one\n')

        done = self.install()
        self.assertEqual(done.returncode, 0, done.stderr)
        installed = self.files()
        for name in programs():
            path = self.root / 'usr/lib/nodalix/shell' / name
            self.assertTrue(os.access(path, os.X_OK), name)
        for path in (
            'etc/pam.d/nodalix-lock',
            'etc/xdg/xdg-desktop-portal-wlr/Nodalix',
            'usr/lib/systemd/user/nodalix-next-session.target',
            'usr/share/dbus-1/services/org.freedesktop.impl.portal.desktop.nodalix.service',
            'usr/share/xdg-desktop-portal/nodalix-portals.conf',
            'usr/share/xdg-desktop-portal/portals/nodalix.portal',
        ):
            self.assertIn(path, installed)

        session = configparser.ConfigParser(interpolation=None)
        session.read(self.root / 'usr/share/wayland-sessions/nodalix-next.desktop')
        entry = session['Desktop Entry']
        self.assertEqual(entry['DesktopNames'], 'Nodalix')
        self.assertTrue(os.access(self.root / entry['Exec'].lstrip('/'), os.X_OK))
        self.assertEqual(other.read_text(), 'the GNOME one\n')

        removed = self.install('--remove')
        self.assertEqual(removed.returncode, 0, removed.stderr)
        self.assertEqual(self.files(), ['usr/share/wayland-sessions/nodalix.desktop'])

    def test_with_a_program_missing_nothing_is_installed(self):
        (self.built / 'nodalix-lock').unlink()
        done = self.install()
        self.assertNotEqual(done.returncode, 0)
        self.assertIn('nodalix-lock', done.stderr)
        self.assertFalse(self.root.exists() and self.files())


if __name__ == '__main__':
    unittest.main()
