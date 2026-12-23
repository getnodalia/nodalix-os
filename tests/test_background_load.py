"""Idle CPU, memory and scheduling cost of Nodalix background helpers."""
from __future__ import annotations

import importlib.util
import json
import re
import tempfile
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]


def load(name: str, relative: str):
    spec = importlib.util.spec_from_file_location(name, ROOT / relative)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def read(relative: str) -> str:
    return (ROOT / relative).read_text(encoding="utf-8")


class UnattendedWorkYieldsToTheDesktopTests(unittest.TestCase):
    SERVICES = (
        "updater/nodalix-update-system.service",
        "updater/nodalix-update-nodalix.service",
        "updater/nodalix-update-firmware.service",
        "updater/nodalix-update-flatpak.service",
        "updater/nodalix-update-flatpak-user@.service",
        "updater/nodalix-update-apps.service",
    )

    def test_automatic_updates_run_at_reduced_priority(self) -> None:
        for relative in self.SERVICES:
            with self.subTest(unit=relative):
                unit = read(relative)
                self.assertIn("Nice=10\n", unit)
                self.assertIn("IOSchedulingClass=best-effort\n", unit)
                self.assertIn("IOSchedulingPriority=7\n", unit)
                # Package-lock holders must never be starved by the idle class.
                self.assertNotIn("IOSchedulingClass=idle", unit)

    def test_home_watching_layout_service_cannot_trip_the_start_limit(self) -> None:
        unit = read("integrations/systemd/nodalix-user-layout.service")
        self.assertIn("StartLimitIntervalSec=0", unit)
        self.assertIn("PathChanged=%h\n", read("integrations/systemd/nodalix-user-layout.path"))


class ZramSwapTuningTests(unittest.TestCase):
    def test_zswap_is_disabled_only_when_zram_swap_is_created(self) -> None:
        dropin = read("integrations/assets/zram-setup-tuning.conf")
        self.assertIn("[Service]", dropin)
        # A failed tuning step must never prevent swap from being created.
        for line in re.findall(r"^ExecStartPost=.*$", dropin, re.M):
            self.assertTrue(line.startswith("ExecStartPost=-"), line)
        self.assertIn("/sys/module/zswap/parameters/enabled", dropin)
        self.assertIn("vm.page-cluster=0", dropin)
        package = read("packaging/nodalix-integrations/PKGBUILD")
        self.assertIn("usr/lib/systemd/system/systemd-zram-setup@.service.d/", package)
        self.assertIn("zram-setup-tuning.conf", package)

    def test_update_scripts_do_not_break_quoting_for_paths_with_spaces(self) -> None:
        script = read("nodalix-apps/bin/nodalix-vinilo-update")
        self.assertNotIn('trap "rm -rf "$TMP"', script)
        self.assertIn("""trap 'rm -rf "$TMP" "$STAGE"' EXIT""", script)


class SteamPollerAvoidsRescanningTests(unittest.TestCase):
    def setUp(self) -> None:
        self.steam = load("steam_auto_gamemode_scan", "integrations/scripts/steam-auto-gamemode.py")
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.mock_proc = mock.patch.object(self.steam, "PROC", self.root)
        self.mock_proc.start()
        self.addCleanup(self.mock_proc.stop)

    def make(self, pid: int) -> Path:
        path = self.root / str(pid)
        path.mkdir()
        return path

    def test_judged_processes_are_skipped_until_they_exec_again(self) -> None:
        self.make(10)
        self.make(11)
        (self.root / "self").mkdir()
        keys = {"10": ("1", "/bin/a"), "11": ("2", "/bin/b")}
        future = self.steam.time.monotonic() + 1000
        with mock.patch.object(self.steam, "process_key", side_effect=lambda p: keys[p.name]):
            ignored = {10: (("1", "/bin/a"), future), 11: (("2", "/bin/b"), future)}
            self.assertEqual([], list(self.steam.candidate_processes({}, ignored)))
            keys["11"] = ("2", "/bin/c")  # exec() replaced the program
            self.assertEqual(["11"], [p.name for p in self.steam.candidate_processes({}, ignored)])
            self.assertNotIn(11, ignored)
            ignored[10] = (("1", "/bin/a"), 0.0)  # verdict expired
            self.assertEqual(["10", "11"], sorted(p.name for p in self.steam.candidate_processes({}, ignored)))

    def test_same_executable_with_a_new_environment_gets_a_new_key(self) -> None:
        pid = self.make(40)
        tail = ["S"] + ["0"] * 49
        def stat(stack: str) -> str:
            fields = list(tail)
            fields[19], fields[25], fields[45], fields[47] = "7", stack, stack, stack
            return "40 (game) " + " ".join(fields)
        (pid / "stat").write_text(stat("100"))
        with mock.patch.object(self.steam.os, "readlink", return_value="/usr/bin/game"):
            first = self.steam.process_key(pid)
            (pid / "stat").write_text(stat("200"))
            self.assertNotEqual(first, self.steam.process_key(pid))

    def test_tracked_and_dead_processes_are_handled(self) -> None:
        self.make(20)
        with mock.patch.object(self.steam, "process_key", return_value=("1", "/x")):
            far = self.steam.time.monotonic() + 1000
            ignored = {20: ("1", far), 99: ("1", far)}
            self.assertEqual([], list(self.steam.candidate_processes({20: ("1", True)}, ignored)))
            self.assertEqual([20], list(ignored))

    def test_only_processes_without_steam_app_id_get_a_final_verdict(self) -> None:
        pid = self.make(30)
        (pid / "environ").write_bytes(b"HOME=/home/u\0")
        with mock.patch.object(self.steam.os, "getuid", return_value=pid.stat().st_uid), \
             mock.patch.object(self.steam, "UID", pid.stat().st_uid):
            self.assertEqual((None, True), self.steam.judge(pid))
            (pid / "environ").write_bytes(b"SteamAppId=440\0")
            # Wine may not have mapped the game executable yet: look again later.
            self.assertEqual((None, False), self.steam.judge(pid))
            (pid / "environ").write_bytes(b"SteamAppId=0\0")
            self.assertEqual((None, True), self.steam.judge(pid))

    def test_idle_polling_is_slower_than_active_polling(self) -> None:
        self.assertGreater(self.steam.IDLE_INTERVAL, self.steam.ACTIVE_INTERVAL)


class GamingDefaultsTests(unittest.TestCase):
    def test_gamemode_is_installed_with_the_service_that_needs_it(self):
        self.assertIn("gamemode", (ROOT / "iso/installer/packages.txt").read_text().split())
        pkgbuild = (ROOT / "packaging/nodalix-integrations/PKGBUILD").read_text()
        depends = next(line for line in pkgbuild.splitlines() if line.startswith("depends="))
        self.assertIn('"gamemode"', depends)

    def test_steam_sync_does_not_start_without_a_steam_library(self):
        unit = (ROOT / "integrations/systemd/steam-desktop-sync.service").read_text()
        script = (ROOT / "integrations/scripts/steam-desktop-sync.py").read_text()
        for root in (".local/share/Steam", ".steam/steam", ".var/app/com.valvesoftware.Steam/.local/share/Steam"):
            self.assertIn(f"ConditionPathExists=|%h/{root}\n", unit)
        self.assertIn("com.valvesoftware.Steam", script)


if __name__ == "__main__":
    unittest.main()
