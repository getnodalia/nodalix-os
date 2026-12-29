"""Going back: reading pacman's log, planning the undo and the recovery point."""

from __future__ import annotations

import subprocess
from pathlib import Path

import pytest

from nxpm import cli, pacman_cli, rollback
from nxpm.config import load_config
from nxpm.engine import Engine
from nxpm.errors import NxpmError

LOG = """\
[2026-12-20T10:00:00+0100] [ALPM] transaction started
[2026-12-20T10:00:00+0100] [ALPM] installed alpha (1-1)
[2026-12-20T10:00:00+0100] [ALPM] transaction completed
[2026-12-23T21:00:00+0100] [PACMAN] Running 'pacman -Syu beta'
[2026-12-23T21:00:00+0100] [ALPM] transaction started
[2026-12-23T21:00:00+0100] [ALPM] upgraded alpha (1-1 -> 2:2.0-1)
[2026-12-23T21:00:00+0100] [ALPM] installed beta (1-1)
[2026-12-23T21:00:00+0100] [ALPM] removed old-lib (3-1)
[2026-12-23T21:00:00+0100] [ALPM] warning: /etc/x installed as /etc/x.pacnew
[2026-12-23T21:00:00+0100] [ALPM] transaction completed
[2026-12-23T21:00:00+0100] [ALPM] transaction started
[2026-12-23T21:00:00+0100] [ALPM] reinstalled beta (1-1)
[2026-12-23T21:00:00+0100] [ALPM] transaction completed
"""
NOW = {"alpha": "2:2.0-1", "beta": "1-1"}
ID = "2026-12-23T21:00:00+0100"


@pytest.fixture
def system(tmp_path):
    log = tmp_path / "pacman.log"
    log.write_text(LOG)
    cache = tmp_path / "pkg"
    cache.mkdir()
    for name in (
        "alpha-1-1-x86_64.pkg.tar.zst", "alpha-1-1-x86_64.pkg.tar.zst.sig", "old-lib-3-1-any.pkg.tar.zst",
        "alpha-docs-1-1-any.pkg.tar.zst",
    ):
        (cache / name).write_text("")
    return log, cache


def test_the_log_gives_each_transaction_and_what_it_did(system):
    log, _cache = system
    latest, first = rollback.read_changes(log)
    assert first.packages == [("alpha", "", "1-1")]
    assert latest.id == ID and latest.completed
    assert latest.packages == [("alpha", "1-1", "2:2.0-1"), ("beta", "", "1-1"), ("old-lib", "3-1", "")]
    assert latest.summary() == "1 updated, 1 installed, 1 removed"
    assert rollback.find_change("", log).id == ID
    assert rollback.read_changes(log.with_name("missing")) == []


@pytest.mark.parametrize("bad", ["../etc", "--root=/", "2026-12-23T21:00:00+0100#x", "a b"])
def test_only_an_id_from_the_log_is_accepted(system, bad):
    with pytest.raises(NxpmError) as error:
        rollback.find_change(bad, system[0])
    assert error.value.code == "invalid-input"


def test_undoing_brings_back_old_files_and_removes_what_was_added(system):
    log, cache = system
    plan = rollback.plan_undo(rollback.find_change(ID, log), NOW, (cache,))
    assert [path.name for path in plan.restore] == ["alpha-1-1-x86_64.pkg.tar.zst", "old-lib-3-1-any.pkg.tar.zst"]
    assert plan.remove == ["beta"]


def test_it_refuses_when_a_package_moved_on_or_the_old_file_is_gone(system):
    log, cache = system
    change = rollback.find_change(ID, log)
    with pytest.raises(NxpmError) as error:
        rollback.plan_undo(change, {**NOW, "alpha": "3-1"}, (cache,))
    assert "changed again" in error.value.message
    (cache / "alpha-1-1-x86_64.pkg.tar.zst").unlink()
    with pytest.raises(NxpmError) as error:
        rollback.plan_undo(change, NOW, (cache,))
    assert error.value.code == "not-found" and "alpha 1-1" in error.value.message


def test_no_recovery_tool_or_protection_off_lets_the_change_go_on(tmp_path):
    rollback.recovery_point(command=tmp_path / "missing")
    command = tmp_path / "nodalix-recovery"
    command.write_text("")
    calls = []

    def run(argv, **_kwargs):
        calls.append(argv)
        return subprocess.CompletedProcess(argv, 0, '{"snapshot_created": false}', "")

    rollback.recovery_point(run=run, command=command)
    assert calls == [[str(command), "pre-update"]]


def test_a_recovery_point_that_fails_stops_the_change(tmp_path):
    command = tmp_path / "nodalix-recovery"
    command.write_text("")
    run = lambda argv, **_kwargs: subprocess.CompletedProcess(argv, 1, '{"error": "No free space"}', "")
    with pytest.raises(NxpmError) as error:
        rollback.recovery_point(run=run, command=command)
    assert "nothing was changed" in error.value.message and "No free space" in error.value.message


def test_undo_asks_the_helper_only_after_showing_the_plan(system, monkeypatch, tmp_path, capsys):
    log, cache = system
    monkeypatch.setattr(rollback, "read_changes", lambda path=log, limit=20, _read=rollback.read_changes: _read(log, limit))
    monkeypatch.setattr(rollback, "installed_versions", lambda: NOW)
    monkeypatch.setattr(rollback, "cache_directories", lambda: (cache,))
    monkeypatch.setattr(rollback, "check_dependents", lambda _plan: None)
    (tmp_path / "undo-change").write_text("")
    monkeypatch.setattr("nxpm.engine.HELPER_DIR", str(tmp_path))
    monkeypatch.setattr("os.geteuid", lambda: 1000)
    calls = []
    monkeypatch.setattr("nxpm.privileged.run_helper", lambda argv, _progress: calls.append(argv))
    subject = Engine(load_config(Path("/does/not/exist")), {"pacman": object()})
    monkeypatch.setattr("nxpm.engine.build_engine", lambda: subject)

    assert cli.main(["undo", "--dry-run"]) == 0
    assert "alpha" in capsys.readouterr().out and calls == []
    assert cli.main(["undo", "-y"]) == 0
    assert calls == [["pkexec", str(tmp_path / "undo-change"), ID]]
    assert cli.main(["changes"]) == 0
    assert "1 updated, 1 installed, 1 removed" in capsys.readouterr().out


def _refusing(output):
    return lambda argv, **_kwargs: subprocess.CompletedProcess(argv, 1, "", output)


def test_it_refuses_to_remove_what_something_else_has_come_to_need(system):
    log, cache = system
    plan = rollback.plan_undo(rollback.find_change(ID, log), NOW, (cache,))
    # alpha goes back to a version that did not need beta.
    rollback.check_dependents(plan, _refusing(":: removing beta breaks dependency 'beta' required by alpha"))
    with pytest.raises(NxpmError) as error:
        rollback.check_dependents(plan, _refusing(":: removing beta breaks dependency 'beta' required by other"))
    assert "other" in error.value.message
    with pytest.raises(NxpmError):
        rollback.check_dependents(plan, _refusing("error: beta is in HoldPkg"))


def test_the_two_steps_of_an_undo_read_as_one_change(system):
    log, _cache = system
    log.write_text(log.read_text() + """\
[2026-12-24T09:00:00+0100] [ALPM] transaction started
[2026-12-24T09:00:00+0100] [ALPM] removed beta (1-1)
[2026-12-24T09:00:00+0100] [ALPM] transaction completed
[2026-12-24T09:00:01+0100] [ALPM] transaction started
[2026-12-24T09:00:01+0100] [ALPM] downgraded alpha (2:2.0-1 -> 1-1)
[2026-12-24T09:00:01+0100] [ALPM] transaction completed
""")
    rollback.join_changes(["2026-12-24T09:00:00+0100", "2026-12-24T09:00:01+0100"], log)
    latest = rollback.find_change("", log)
    assert latest.id == "2026-12-24T09:00:00+0100" and latest.completed
    assert latest.packages == [("beta", "1-1", ""), ("alpha", "2:2.0-1", "1-1")]


def test_a_failed_reinstall_puts_back_what_was_removed(system, monkeypatch):
    log, cache = system
    (cache / "beta-1-1-any.pkg.tar.zst").write_text("")
    plan = rollback.plan_undo(rollback.find_change(ID, log), NOW, (cache,))
    assert [path.name for path in plan.reinstall] == ["beta-1-1-any.pkg.tar.zst"]
    monkeypatch.setattr(rollback, "read_changes", lambda limit=20: [])
    calls = []

    def run(argv, *_args):
        calls.append((argv[1], Path(argv[-1]).name))
        if len(calls) == 2:
            raise NxpmError("failed", "could not satisfy dependencies")

    monkeypatch.setattr(pacman_cli, "_run", run)
    with pytest.raises(NxpmError) as error:
        pacman_cli._remove_then_restore(plan, lambda *_args: None)
    assert "nothing was changed" in error.value.message
    assert calls == [("-Rdd", "beta"), ("-U", "old-lib-3-1-any.pkg.tar.zst"), ("-U", "beta-1-1-any.pkg.tar.zst")]
