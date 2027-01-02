"""Nodalix Login boot selection and safe migration without touching a real seat."""
from importlib.util import module_from_spec, spec_from_file_location
from pathlib import Path
import stat
import subprocess
import tempfile
import tomllib
import unittest
from unittest import mock

from test_updater import UPDATER

DATA = Path(__file__).resolve().parents[1] / "compositor/data/login"
SPEC = spec_from_file_location("login_selection", DATA / "manager.py")
MANAGER = module_from_spec(SPEC)
SPEC.loader.exec_module(MANAGER)


class LoginSeatTests(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.root = Path(work.name)
        self.alias = self.root / "etc/systemd/system/display-manager.service"
        self.alias.parent.mkdir(parents=True)
        self.alias.symlink_to(MANAGER.GDM)
        for obj, attr, value in ((MANAGER, "ALIAS", self.alias),
                                 (MANAGER.os, "geteuid", mock.Mock(return_value=0)),
                                 (MANAGER, "system_file", mock.Mock())):
            patch = mock.patch.object(obj, attr, value)
            patch.start()
            self.addCleanup(patch.stop)

    def test_trial_never_enables_a_manager_or_launches_a_user_automatically(self):
        target = (DATA / "nodalix-login-trial.target").read_text()
        self.assertIn("Wants=nodalix-login.service", target.splitlines())
        self.assertNotIn("[Install]", target)
        unit = (DATA / "nodalix-login.service").read_text().splitlines()
        self.assertIn("RefuseManualStart=yes", unit)
        self.assertIn("OnFailure=gdm.service", unit)
        self.assertIn("Restart=always", unit)
        self.assertIn("StartLimitBurst=3", unit)
        self.assertIn("Conflicts=getty@tty1.service gdm.service greetd.service", unit)
        self.assertIn("RuntimeDirectory=nodalix-login", unit)
        self.assertIn("ExecStart=/usr/lib/nodalix/login/greetd --config /usr/lib/nodalix/login/greetd.toml", unit)
        config = tomllib.loads((DATA / "greetd.toml").read_text())
        self.assertNotIn("initial_session", config)
        self.assertEqual(config["terminal"]["vt"], 1)
        self.assertFalse(config["general"]["source_profile"])
        self.assertEqual(config["default_session"], {
            "user": "nodalix-greeter", "command": "/usr/lib/nodalix/login/start-greeter",
        })
        lines = (DATA / "sway.conf").read_text().splitlines()
        self.assertIn("xwayland disable", lines)
        self.assertEqual([x for x in lines if x.startswith("exec")], [
            'exec "/usr/lib/nodalix/shell/nodalix-login --greetd; /usr/bin/swaymsg exit"'])
        self.assertFalse(any(x.startswith(("include", "bindsym", "bindcode")) for x in lines))

    def test_select_requires_greetd_session_and_keeps_recovery_after_missing_broker(self):
        actual = "Service=greetd\nClass=user\nSeat=seat0\nActive=yes\nUser=1000\n"
        with mock.patch.object(MANAGER, "check"), mock.patch.object(subprocess, "run") as run, \
                mock.patch.object(subprocess, "check_output", side_effect=["2 1000 demo seat0", actual]):
            MANAGER.select(MANAGER.LOGIN)
            self.assertEqual(self.alias.readlink(), MANAGER.LOGIN)
            self.assertEqual([call.args[0][1:] for call in run.call_args_list], [
                ["is-active", "--quiet", "nodalix-login-trial.target"],
                ["is-active", "--quiet", "nodalix-login.service"]])
        with mock.patch.object(MANAGER, "check", side_effect=FileNotFoundError):
            MANAGER.select(MANAGER.GDM)
            self.assertEqual(self.alias.readlink(), MANAGER.GDM)
            MANAGER.select(MANAGER.GDM)
            self.assertEqual(self.alias.readlink(), MANAGER.GDM)

    def test_foreign_alias_non_root_and_missing_software_fail_closed(self):
        with mock.patch.object(MANAGER, "check", side_effect=FileNotFoundError):
            with self.assertRaises(FileNotFoundError):
                MANAGER.select(MANAGER.LOGIN)
            self.assertEqual(self.alias.readlink(), MANAGER.GDM)
        with mock.patch.object(MANAGER.os, "geteuid", return_value=1000):
            with self.assertRaises(PermissionError):
                MANAGER.select(MANAGER.LOGIN)
            self.assertEqual(self.alias.readlink(), MANAGER.GDM)
        self.alias.unlink()
        self.alias.symlink_to("custom.service")
        with self.assertRaises(ValueError):
            MANAGER.select(MANAGER.GDM)
        self.assertEqual(self.alias.readlink(), Path("custom.service"))

    def test_does_not_promote_a_greeter_or_a_gdm_session(self):
        fields = "Service=greetd\nClass=user\nSeat=seat0\nActive=yes\nUser=1000\n"
        for source, value in [("greetd", "gdm-password"), ("user", "greeter"), ("seat0", "seat1"),
                              ("yes", "no"), ("1000", "0"), ("1000", "626")]:
            with self.subTest(value=value), mock.patch.object(MANAGER, "check"), \
                    mock.patch.object(subprocess, "run"), mock.patch.object(
                        subprocess, "check_output", side_effect=["2 1000 demo", fields.replace(source, value)]):
                with self.assertRaises(ValueError):
                    MANAGER.select(MANAGER.LOGIN)
                self.assertEqual(self.alias.readlink(), MANAGER.GDM)

    def test_once_restores_gdm_before_starting_the_trial(self):
        unit = (DATA / "nodalix-login-once.service").read_text().splitlines()
        self.assertIn("OnFailure=gdm.service", unit)
        self.assertIn("RefuseManualStart=yes", unit)
        self.assertIn("ExecStartPre=/usr/bin/python3 -I /usr/lib/nodalix/login/manager.py consume", unit)
        self.assertIn("ExecStart=/usr/bin/systemctl --no-block start nodalix-login-trial.target", unit)
        with mock.patch.object(MANAGER, "check", side_effect=ValueError):
            with self.assertRaises(ValueError):
                MANAGER.select(MANAGER.ONCE)
        self.assertEqual(self.alias.readlink(), MANAGER.GDM)
        with mock.patch.object(MANAGER, "check"):
            MANAGER.select(MANAGER.ONCE)
        self.assertEqual(self.alias.readlink(), MANAGER.ONCE)
        MANAGER.select(MANAGER.GDM, consume=True)
        self.assertEqual(self.alias.readlink(), MANAGER.GDM)
        with self.assertRaises(ValueError):
            MANAGER.select(MANAGER.GDM, consume=True)

    def test_interrupted_switch_preserves_alias(self):
        with mock.patch.object(MANAGER, "check"), mock.patch.object(MANAGER, "trial_session"), \
                mock.patch.object(MANAGER.os, "replace", side_effect=OSError("read-only")):
            with self.assertRaises(OSError):
                MANAGER.select(MANAGER.LOGIN)
        self.assertEqual(self.alias.readlink(), MANAGER.GDM)
        self.assertEqual(list(self.alias.parent.iterdir()), [self.alias])

    def test_migration_removes_only_the_obsolete_broker(self):
        native = MANAGER.UNITS / "nodalix-native-seat.service"
        for selected, active in ((native, False), (MANAGER.GDM, False), (MANAGER.UNITS / "greetd.service", False),
                                 (MANAGER.LOGIN, False), (MANAGER.ONCE, False), (MANAGER.GDM, True)):
            self.alias.unlink()
            self.alias.symlink_to(selected)
            if active:
                (self.root / "run/nodalix-login").mkdir(parents=True)
            with self.subTest(selected=selected, active=active), mock.patch.object(
                    subprocess, "run", side_effect=[mock.Mock(stdout="greetd\ngreetd-regreet\nhyprland\n"),
                                                   mock.Mock(returncode=0, stdout="")]) as run, \
                    mock.patch.object(UPDATER, "atomic_text"):
                UPDATER.retire_legacy_desktop(root=self.root)
                expected = ["greetd-regreet", "hyprland"]
                removal = "-Rn"
                if not active and selected not in (native, MANAGER.LOGIN, MANAGER.ONCE):
                    expected.insert(0, "greetd")
                    removal = "-Rns"
                self.assertEqual(run.call_args.args[0], ["pacman", removal, "--noconfirm", *expected])


class LoginPreflightTests(unittest.TestCase):
    def test_native_seat_has_a_console_instead_of_gdm(self):
        unit = (DATA / "nodalix-native-seat.service").read_text().splitlines()
        self.assertIn("OnFailure=getty@tty2.service", unit)
        self.assertNotIn("OnFailure=gdm.service", unit)
        self.assertIn("ExecStartPre=/usr/bin/python3 -I /usr/lib/nodalix/login/manager.py check-native", unit)
        with mock.patch.object(Path, "exists", return_value=False), \
                mock.patch.object(MANAGER, "system_file") as check, \
                mock.patch.object(MANAGER, "greeter_account") as account:
            MANAGER.native_check()
            account.assert_called_once()
            paths = [call.args[0] for call in check.call_args_list]
            self.assertNotIn(MANAGER.GDM, paths)
            self.assertIn(Path("/usr/lib/pam.d/greetd"), paths)
            self.assertIn(Path("/usr/lib/nodalix/shell/nodalix-login"), paths)
        with mock.patch.object(Path, "exists", side_effect=[False, True]):
            with self.assertRaises(ValueError):
                MANAGER.native_check()

    def test_system_file_requires_regular_root_owned_non_writable_inputs(self):
        for uid, mode in [(0, stat.S_IFREG | 0o666), (0, stat.S_IFLNK | 0o755), (1000, stat.S_IFREG | 0o644)]:
            path = mock.Mock()
            path.lstat.return_value = mock.Mock(st_uid=uid, st_mode=mode)
            with self.assertRaises(ValueError):
                MANAGER.system_file(path)

    def test_greeter_must_have_a_dedicated_non_root_account(self):
        for record in ("", "nodalix-greeter:x:0:1::/:/bin/false", "nodalix-greeter:x:23:0::/:/bin/false",
                       "nodalix-greeter:x:1000:1000::/:/bin/sh"):
            with self.subTest(record=record), mock.patch.object(MANAGER, "system_file"), \
                    mock.patch.object(Path, "exists", return_value=False), \
                    mock.patch.object(Path, "read_text", return_value=record):
                with self.assertRaises(ValueError):
                    MANAGER.check()
