"""Brújula updates between Nodalix releases, from the signed repository."""
import importlib.util
import io
import shutil
import subprocess
import tarfile
import tempfile
import unittest
from importlib.machinery import SourceFileLoader
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("independent_apps", ROOT / "updater/independent_apps.py")
apps = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(apps)

REAL_RUN = subprocess.run
NAME = "nodalix-brujula"
FILE = "nodalix-brujula-0.13.0-1-x86_64.pkg.tar.zst"


def database(entries):
    blob = io.BytesIO()
    with tarfile.open(fileobj=blob, mode="w:gz") as archive:
        for name, version, filename, digest, size in entries:
            body = (
                f"%FILENAME%\n{filename}\n\n%NAME%\n{name}\n\n%VERSION%\n{version}\n\n"
                f"%CSIZE%\n{size}\n\n%SHA256SUM%\n{digest}\n\n"
            ).encode()
            member = tarfile.TarInfo(f"{name}-{version}/desc")
            member.size = len(body)
            archive.addfile(member, io.BytesIO(body))
    return blob.getvalue()


class SignedRepository(unittest.TestCase):
    """A repository signed with real GnuPG; pacman, vercmp and bsdtar are stood in for."""

    @classmethod
    def setUpClass(cls):
        cls.keys = tempfile.TemporaryDirectory()
        cls.addClassCleanup(cls.keys.cleanup)
        cls.rings = {}
        cls.prints = {}
        for owner in ("nodalix", "stranger"):
            home = Path(cls.keys.name) / owner
            home.mkdir(mode=0o700)
            gpg = ["gpg", "--homedir", str(home), "--batch", "--pinentry-mode", "loopback", "--passphrase", ""]
            REAL_RUN([*gpg, "--quick-generate-key", f"{owner}@example.invalid", "ed25519", "sign", "never"],
                     check=True, capture_output=True)
            ring = home / "ring.gpg"
            ring.write_bytes(REAL_RUN([*gpg, "--export"], check=True, capture_output=True).stdout)
            listing = REAL_RUN([*gpg, "--with-colons", "--list-keys"], check=True, capture_output=True, text=True)
            cls.rings[owner] = ring
            cls.prints[owner] = next(
                line.split(":")[9] for line in listing.stdout.splitlines() if line.startswith("fpr:")
            )
        cls.addClassCleanup(
            lambda: [REAL_RUN(["gpgconf", "--homedir", str(Path(cls.keys.name) / o), "--kill", "all"],
                              capture_output=True) for o in cls.rings]
        )

    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.server = Path(work.name) / "server"
        self.work = Path(work.name) / "work"
        self.server.mkdir()
        self.work.mkdir()
        self.installed = {NAME: "0.10.3-1", "glibc": "2.42-1"}
        self.unsatisfied = []
        self.info = {"pkgname": [NAME], "pkgver": ["0.13.0-1"], "depend": ["gtk4", "glibc>=2.42"]}
        self.transactions = []
        self.publish()
        for patch in (
            mock.patch.object(apps, "KEYRING", self.rings["nodalix"]),
            mock.patch.object(apps, "FINGERPRINT", self.prints["nodalix"]),
            mock.patch.object(apps, "PACMAN_LOCK", self.server / "no-lock"),
            mock.patch.object(apps, "download", self.download),
            mock.patch.object(apps, "package_info", lambda path: self.info),
            mock.patch.object(apps.subprocess, "run", self.run_command),
        ):
            patch.start()
            self.addCleanup(patch.stop)

    def sign(self, path, owner="nodalix"):
        Path(f"{path}.sig").unlink(missing_ok=True)
        REAL_RUN(["gpg", "--homedir", str(Path(self.keys.name) / owner), "--batch", "--pinentry-mode",
                  "loopback", "--passphrase", "", "--detach-sign", str(path)], check=True, capture_output=True)

    def publish(self, version="0.13.0-1", package_signer="nodalix", database_signer="nodalix"):
        package = self.server / FILE
        package.write_bytes(b"new browser")
        self.sign(package, package_signer)
        import hashlib
        digest = hashlib.sha256(package.read_bytes()).hexdigest()
        db = self.server / "nodalix.db"
        db.write_bytes(database([(NAME, version, FILE, digest, package.stat().st_size),
                                 ("linux-nodalix", "7.3.1-1", "linux.pkg.tar.zst", "a" * 64, 10)]))
        self.sign(db, database_signer)

    def download(self, name, destination, limit):
        shutil.copyfile(self.server / name, destination)

    def run_command(self, command, **kwargs):
        program = Path(command[0]).name
        if program == "vercmp":
            key = lambda v: [int(x) for x in v.replace("-", ".").split(".")]
            a, b = key(command[1]), key(command[2])
            return subprocess.CompletedProcess(command, 0, stdout=f"{(a > b) - (a < b)}\n")
        if program == "pacman" and command[1] == "-Q":
            version = self.installed.get(command[-1])
            return subprocess.CompletedProcess(command, 0 if version else 1,
                                               stdout=f"{command[-1]} {version}\n" if version else "")
        if program == "pacman" and command[1] == "-T":
            return subprocess.CompletedProcess(command, 127 if self.unsatisfied else 0,
                                               stdout="\n".join(self.unsatisfied))
        if program == "pacman":
            self.transactions.append((command[1], Path(command[-1]).name, Path(command[-1]).read_bytes()))
            return subprocess.CompletedProcess(command, 0)
        return REAL_RUN(command, **kwargs)

    def update(self):
        rows = apps.pending(self.work)
        for row in rows:
            apps.install(row, self.work)
        return rows



class SignedUpdateTests(SignedRepository):
    def test_a_newer_signed_browser_is_installed(self):
        self.update()
        self.assertEqual(self.transactions, [("-U", FILE, b"new browser")])

    def test_same_or_older_version_is_left_alone(self):
        for current in ("0.13.0-1", "0.14.0-1"):
            self.installed[NAME] = current
            self.assertEqual(apps.pending(self.work), [])
            for leftover in self.work.iterdir():
                leftover.unlink()

    def test_a_machine_without_the_browser_never_touches_the_network(self):
        del self.installed[NAME]
        with mock.patch.object(apps, "download", side_effect=AssertionError("network")):
            self.assertEqual(apps.pending(self.work), [])

    def test_a_database_signed_by_another_key_is_refused(self):
        self.publish(database_signer="stranger")
        with self.assertRaisesRegex(apps.IndependentError, "Firma no válida"):
            self.update()
        self.assertEqual(self.transactions, [])

    def test_a_package_signed_by_another_key_is_refused(self):
        self.publish(package_signer="stranger")
        with self.assertRaisesRegex(apps.IndependentError, "Firma no válida"):
            self.update()
        self.assertEqual(self.transactions, [])

    def test_a_swapped_package_is_refused(self):
        (self.server / FILE).write_bytes(b"old browser")
        with self.assertRaisesRegex(apps.IndependentError, "no coincide"):
            self.update()
        self.assertEqual(self.transactions, [])

    def test_a_package_that_is_not_the_one_announced_is_refused(self):
        self.info["pkgver"] = ["0.9.0-1"]
        with self.assertRaisesRegex(apps.IndependentError, "no es el paquete anunciado"):
            self.update()
        self.assertEqual(self.transactions, [])

    def test_an_outdated_system_waits_instead_of_a_partial_upgrade(self):
        self.unsatisfied = ["glibc>=2.42"]
        with self.assertRaisesRegex(apps.IndependentError, "después de actualizar el sistema"):
            self.update()
        self.assertEqual(self.transactions, [])

    def test_a_dependency_that_is_not_installed_is_left_to_pacman(self):
        self.unsatisfied = ["libwebp"]
        self.update()
        self.assertEqual(len(self.transactions), 1)

    def test_a_busy_package_manager_is_retried(self):
        (self.server / "no-lock").touch()
        with self.assertRaises(apps.Offline):
            self.update()
        self.assertEqual(self.transactions, [])

    def test_exit_status_tells_systemd_what_to_retry(self):
        with mock.patch.object(apps.os, "geteuid", return_value=0), \
                mock.patch.object(apps, "CACHE", self.work):
            with mock.patch.object(apps, "pending", side_effect=apps.Offline("sin red")):
                self.assertEqual(apps.main(["update"]), 75)
            with mock.patch.object(apps, "pending", side_effect=apps.IndependentError("HTTP 404")):
                self.assertEqual(apps.main(["update"]), 1)
            self.assertEqual(apps.main(["update"]), 0)
        self.assertEqual(self.transactions[-1][0], "-U")


class PublishedVersionTests(SignedRepository):
    """The CI check reads the same signed database before starting a build."""

    def test_reads_the_version_only_from_a_database_signed_by_the_repository_key(self):
        spec = importlib.util.spec_from_file_location("behind_published", ROOT / "tools/ci-brujula-behind.py")
        behind = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(behind)
        entries = [(name, "0.13.0-1", f"{name}.pkg.tar.zst", "a" * 64, 10)
                   for name in ("nodalix-keyring", "nodalix-release", "linux-nodalix", NAME)]
        db = self.server / "nodalix.db"
        db.write_bytes(database(entries))

        def fetch(filename, destination, limit, root):
            shutil.copyfile(self.server / filename, destination)

        public = self.rings["nodalix"]
        with mock.patch.object(behind.repository, "fetch", fetch), \
                mock.patch.object(behind.repository, "PUBLIC_KEY", public), \
                mock.patch.object(behind.repository.subprocess, "run", REAL_RUN):
            self.sign(db)
            self.assertEqual(behind.published_version(), "0.13.0")
            self.sign(db, "stranger")
            with self.assertRaises(subprocess.CalledProcessError):
                behind.published_version()


class ReleaseDoesNotDowngradeTests(unittest.TestCase):
    """An older browser in a Nodalix release must not replace a newer installed one."""

    @classmethod
    def setUpClass(cls):
        loader = SourceFileLoader("updater_independent", str(ROOT / "updater/nodalix-updater"))
        spec = importlib.util.spec_from_loader(loader.name, loader)
        cls.updater = importlib.util.module_from_spec(spec)
        loader.exec_module(cls.updater)

    def selected(self, installed, order):
        manifest = {"components": [
            {"id": "brujula", "package": NAME, "version": "0.12.1", "required": True},
            {"id": "apps", "package": "nodalix-apps", "version": "0.8.0", "required": True},
        ]}

        def run(command, **kwargs):
            if command[0] == "vercmp":
                return subprocess.CompletedProcess(command, 0, stdout=f"{order}\n")
            return subprocess.CompletedProcess(command, 0 if installed else 1,
                                               stdout=f"{NAME} {installed}\n" if installed else "")

        with mock.patch.object(self.updater.subprocess, "run", run):
            return [item["id"] for item in self.updater.selected_components(manifest)]

    def test_a_newer_browser_is_kept(self):
        self.assertEqual(self.selected("0.13.0-1", 1), ["apps"])

    def test_an_older_or_equal_browser_follows_the_release(self):
        self.assertEqual(self.selected("0.10.3-1", -1), ["brujula", "apps"])
        self.assertEqual(self.selected("0.12.1-1", 0), ["brujula", "apps"])

    def test_a_missing_browser_is_installed(self):
        self.assertEqual(self.selected(None, 1), ["brujula", "apps"])

    def test_the_updater_and_the_app_updater_agree_on_the_packages(self):
        self.assertEqual(self.updater.INDEPENDENT_PACKAGES, apps.PACKAGES)


class ScheduleTests(unittest.TestCase):
    def test_it_is_enabled_by_default_through_the_shared_transaction(self):
        service = (ROOT / "updater/nodalix-update-independent.service").read_text()
        package = (ROOT / "packaging/nodalix-updater/PKGBUILD").read_text()
        transaction = (ROOT / "updater/nodalix-update-transaction").read_text()
        self.assertIn("update-transaction independent --automatic", service)
        self.assertIn("ConditionPathExists=!/run/archiso", service)
        self.assertIn("timers.target.wants/nodalix-update-independent.timer", package)
        self.assertIn("independent_apps.py", package)
        self.assertIn("'independent': [['/usr/bin/python'", transaction)

    def test_installed_systems_need_no_extra_pacman_repository(self):
        # Adding one would let an outage of the site block every `pacman -Syu`.
        self.assertNotIn("pacman.conf", (ROOT / "updater/independent_apps.py").read_text().split('"""', 2)[2])


if __name__ == "__main__":
    unittest.main()
