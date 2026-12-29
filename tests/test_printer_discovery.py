"""Network printers are found out of the box, and Office documents keep their layout."""
import importlib.machinery
import importlib.util
from pathlib import Path
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
loader = importlib.machinery.SourceFileLoader('gnome_migrate', str(ROOT / 'gnome/session/nodalix-gnome-migrate'))
SYSTEM = importlib.util.module_from_spec(importlib.util.spec_from_loader('gnome_migrate', loader))
loader.exec_module(SYSTEM)

ARCH_HOSTS = 'hosts: mymachines resolve [!UNAVAIL=return] files myhostname dns\n'


class PrinterDiscoveryTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        (self.root / 'etc').mkdir()
        self.nsswitch = self.root / 'etc/nsswitch.conf'
        self.nsswitch.write_text('passwd: files systemd\n' + ARCH_HOSTS)
        self.calls = []

    def runner(self, command, **_):
        self.calls.append(command)

    def install_avahi(self):
        units = self.root / 'usr/lib/systemd/system'
        units.mkdir(parents=True)
        (units / 'avahi-daemon.service').write_text('')

    def test_enables_avahi_and_local_names_once(self):
        self.install_avahi()
        self.assertTrue(SYSTEM.enable_printer_discovery(self.root, self.runner))
        self.assertEqual(
            self.nsswitch.read_text(),
            'passwd: files systemd\nhosts: mymachines mdns_minimal [NOTFOUND=return] '
            'resolve [!UNAVAIL=return] files myhostname dns\n')
        self.assertEqual(self.calls[0][-2:], ['enable', 'avahi-daemon.service'])
        # Someone who turns it off afterwards keeps it off.
        self.nsswitch.write_text(ARCH_HOSTS)
        self.assertFalse(SYSTEM.enable_printer_discovery(self.root, self.runner))
        self.assertEqual(self.nsswitch.read_text(), ARCH_HOSTS)
        self.assertEqual(len(self.calls), 1)

    def test_keeps_a_local_names_setup_of_the_users_own(self):
        self.install_avahi()
        self.nsswitch.write_text('hosts: files mdns4_minimal [NOTFOUND=return] dns\n')
        SYSTEM.enable_printer_discovery(self.root, self.runner)
        self.assertEqual(self.nsswitch.read_text(), 'hosts: files mdns4_minimal [NOTFOUND=return] dns\n')

    def test_waits_until_avahi_is_installed(self):
        self.assertFalse(SYSTEM.enable_printer_discovery(self.root, self.runner))
        self.assertEqual(self.calls, [])
        self.install_avahi()
        self.assertTrue(SYSTEM.enable_printer_discovery(self.root, self.runner))

    def test_runs_on_systems_already_migrated_to_gnome(self):
        self.install_avahi()
        marker = self.root / 'var/lib/nodalix-updater/migrations/gnome-0.3.0/completed.json'
        marker.parent.mkdir(parents=True)
        marker.write_text('{}')
        SYSTEM.migrate(self.root, self.runner)
        self.assertIn('mdns_minimal', self.nsswitch.read_text())


class DependencyTests(unittest.TestCase):
    def test_clean_installs_and_upgrades_get_the_packages(self):
        iso = (ROOT / 'iso/installer/packages.txt').read_text().split()
        pkgbuild = (ROOT / 'packaging/nodalix-gnome/PKGBUILD').read_text()
        depends = next(line for line in pkgbuild.splitlines() if line.startswith('depends='))
        for name in ('avahi', 'nss-mdns', 'ttf-liberation', 'ttf-carlito', 'ttf-caladea'):
            self.assertIn(name, iso)
            self.assertIn(f'"{name}"', depends)


class PackagingTests(unittest.TestCase):
    def test_the_package_installs_the_resolved_drop_in(self):
        package = (ROOT / 'packaging/nodalix-gnome/PKGBUILD').read_text()
        self.assertIn('"$pkgdir/usr/lib/systemd/resolved.conf.d/50-nodalix-mdns.conf"', package)


if __name__ == '__main__':
    unittest.main()
