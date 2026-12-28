import os
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "tools/ci-verify-install.py"
VERIFY = runpy.run_path(str(SCRIPT))
KEY = "3DE029728CDE1828E18B437930D356AC0F6AB1CF"


class InstalledCandidateTests(unittest.TestCase):
    def test_only_a_valid_primary_repository_key_is_accepted(self):
        verify = VERIFY["verify_repository_key"]
        fingerprint = f"fpr:::::::::{KEY}:"
        verify(f"pub:f:\n{fingerprint}\nsub:f:\nfpr:::::::::OTHER:")
        for invalid in (
            "", "pub:f:", f"pub:f:\nfpr:::::::::OTHER:\nsub:f:\n{fingerprint}",
            f"pub:f:\nsub:f:\n{fingerprint}", f"pub:f:\npub:r:\n{fingerprint}",
            *(f"pub:{validity}:\n{fingerprint}" for validity in ("-", "m", "e", "r", "d")),
        ):
            with self.subTest(listing=invalid), self.assertRaises(RuntimeError):
                verify(invalid)

    def test_migration_reports_leftover_packages_paths_and_broken_symlinks(self):
        verify = VERIFY["verify_migration"]
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            verify(root, ["gnome-shell", "nodalix-shell-tools"])
            for package in ("hyprland", "quickshell", "greetd-regreet", "nodalix-shell",
                            "xdg-desktop-portal-hyprland"):
                with self.subTest(package=package), self.assertRaisesRegex(RuntimeError, package):
                    verify(root, ["gnome-shell", package])
            for relative in VERIFY["LEGACY_PATHS"]:
                path = root / relative
                path.parent.mkdir(parents=True, exist_ok=True)
                for broken_link in (False, True):
                    if broken_link:
                        path.symlink_to("missing")
                    else:
                        path.touch()
                    with self.subTest(path=relative), self.assertRaisesRegex(RuntimeError, relative):
                        verify(root, [])
                    path.unlink()

    def test_clean_install_checks_the_configured_keyring_before_boot(self):
        results = ["/tmp/example/gnupg\n", f"pub:-:\nfpr:::::::::{KEY}:\n"]
        with patch.dict(os.environ, NODALIX_CI_CONTAINER="1"), \
                patch.object(sys, "argv", [str(SCRIPT), "clean"]), \
                patch.object(subprocess, "check_output", side_effect=results) as run, \
                self.assertRaises(RuntimeError):
            VERIFY["main"]()
        self.assertIn("/tmp/example/gnupg", run.call_args.args[0])

    def test_failed_inventory_is_not_an_empty_system(self):
        results = ["/etc/pacman.d/gnupg\n", f"pub:f:\nfpr:::::::::{KEY}:\n",
                   subprocess.CalledProcessError(1, ["pacman", "-Qq"])]
        with patch.dict(os.environ, NODALIX_CI_CONTAINER="1"), \
                patch.object(sys, "argv", [str(SCRIPT), "migrated"]), \
                patch.object(subprocess, "check_output", side_effect=results), \
                self.assertRaises(subprocess.CalledProcessError):
            VERIFY["main"]()

    def test_both_containers_initialize_before_install_and_verify_after(self):
        for name, transaction, mode in (
            ("clean-install", "pacman -U", "clean"),
            ("migrate-024", "python /src/updater/nodalix-migrate-gnome", "migrated"),
        ):
            script = (ROOT / f"tools/ci-{name}.sh").read_text()
            self.assertLess(script.index("NODALIX_CI_CONTAINER"), script.index("pacman-key --init"))
            self.assertLess(script.index("pacman-key --init"), script.index(transaction))
            self.assertLess(script.index(transaction), script.index(f"python /src/tools/ci-verify-install.py {mode}"))


if __name__ == "__main__":
    unittest.main()
