"""Official packages through pacman: progress, cancelling, freshness and the helpers."""

from __future__ import annotations

import io
import os
import subprocess
import sys
import threading
import time
from pathlib import Path

import pytest

from nxpm import pacman_cli, privileged
from nxpm.config import load_config
from nxpm.engine import Engine
from nxpm.errors import NxpmError
from nxpm.transactions import TransactionManager

SOURCE = str(Path(__file__).resolve().parents[1] / "src")

# A stand-in pacman: it writes what it was asked to a log and prints what the
# real one prints without a terminal.
FAKE_PACMAN = """#!{python}
import os, sys, time
with open(os.environ["FAKE_LOG"], "a") as log:
    log.write(" ".join(sys.argv[1:]) + "\\n")
phase = "download" if "-Syuw" in sys.argv else "apply"
failure = os.environ.get("FAKE_FAIL_" + phase.upper())
if failure:
    print(failure)
    sys.exit(1)
print(":: Synchronizing package databases...")
print("Packages (2) bash-2-1  zsh-1-1")
print(":: Retrieving packages...")
print(" bash-2-1-x86_64 downloading...", flush=True)
if phase == "download" and os.environ.get("FAKE_SLOW"):
    time.sleep(30)
print(" zsh-1-1-any downloading...")
if phase == "apply":
    print(":: Processing package changes...")
    print("upgrading bash...")
    print("installing zsh...")
    print(":: Running post-transaction hooks...")
    print("(1/1) Arming ConditionNeedsUpdate...")
"""


@pytest.fixture
def fake_pacman(tmp_path, monkeypatch):
    folder = tmp_path / "bin"
    folder.mkdir()
    program = folder / "pacman"
    program.write_text(FAKE_PACMAN.format(python=sys.executable))
    program.chmod(0o755)
    log = tmp_path / "pacman.log"
    log.write_text("")
    monkeypatch.setenv("PATH", f"{folder}{os.pathsep}{os.environ['PATH']}")
    monkeypatch.setenv("FAKE_LOG", str(log))
    monkeypatch.setattr(pacman_cli.shutil, "which", lambda name: None)
    database = tmp_path / "db"
    (database / "local").mkdir(parents=True)
    return lambda: log.read_text().splitlines(), {"staging": tmp_path / "staging", "database": database}


def test_install_downloads_first_and_always_with_a_full_upgrade(fake_pacman):
    calls, places = fake_pacman
    steps = []
    pacman_cli.apply_packages(["zsh"], lambda *step: steps.append(step), **places)
    download, install = calls()
    assert download.startswith("-Syuw ") and f"--dbpath {places['staging']}" in download
    assert install.startswith("-Syu ") and "--dbpath" not in install
    for command in (download, install):
        assert "--ignore=linux-nodalix" in command
        assert command.endswith("--needed -- zsh")
    assert os.readlink(places["staging"] / "local") == str(places["database"] / "local")
    fractions = [fraction for fraction, _message in steps]
    assert fractions == sorted(fractions) and fractions[-1] == 1.0
    messages = [message for _fraction, message in steps]
    assert "Downloading packages (1 of 2)" in messages
    assert "Updating bash (1 of 2)" in messages and "Installing zsh (2 of 2)" in messages


def test_a_full_upgrade_names_no_packages(fake_pacman):
    calls, places = fake_pacman
    pacman_cli.apply_packages([], lambda *_: None, **places)
    assert all("--" + " " not in command and "--needed" not in command for command in calls())


def test_cancelling_the_download_leaves_the_system_alone(fake_pacman, monkeypatch):
    calls, places = fake_pacman
    monkeypatch.setenv("FAKE_SLOW", "1")
    cancelled = threading.Event()
    allowed = []

    def progress(_fraction, message):
        if message.startswith("Downloading packages (1"):
            cancelled.set()

    started = time.monotonic()
    with pytest.raises(NxpmError) as error:
        pacman_cli.apply_packages(["zsh"], progress, cancelled, allowed.append, **places)
    assert error.value.code == "cancelled"
    assert time.monotonic() - started < 15
    assert [command.split()[0] for command in calls()] == ["-Syuw"]
    assert allowed == [True, False]


@pytest.mark.parametrize(
    "output, code",
    [
        ("error: failed retrieving file 'core.db' from example.org : Could not resolve host", "offline"),
        ("error: failed to init transaction (unable to lock database)", "busy"),
        ("error: target not found: nothing", "not-found"),
        ("error: failed to commit transaction (conflicting files)", "failed"),
    ],
)
def test_pacman_failures_have_stable_codes(fake_pacman, monkeypatch, output, code):
    calls, places = fake_pacman
    monkeypatch.setenv("FAKE_FAIL_DOWNLOAD", output)
    with pytest.raises(NxpmError) as error:
        pacman_cli.apply_packages(["zsh"], lambda *_: None, **places)
    assert error.value.code == code
    assert len(calls()) == 1


@pytest.mark.parametrize("bad", ["-Rns", "--config=/tmp/x", "core/bash", "bash zsh", "", "a\n"])
def test_names_that_pacman_would_read_as_something_else_are_refused(bad):
    with pytest.raises(NxpmError):
        pacman_cli.check_names([bad])
    with pytest.raises(NxpmError):
        Engine(load_config(Path("/does/not/exist")), {"pacman": object()}).install(f"pacman:{bad}", "")


def completed(code, out=""):
    return lambda *_args, **_kwargs: subprocess.CompletedProcess([], code, out, "")


def test_updates_are_read_from_private_databases(monkeypatch, tmp_path):
    monkeypatch.setenv("XDG_CACHE_HOME", str(tmp_path))
    seen = {}

    def run(argv, **kwargs):
        seen.update(argv=argv, env=kwargs["env"])
        text = "bash 1-1 -> 2-1\nlinux-nodalix 1 -> 2\nheld 1 -> 2 [ignored]\n"
        return subprocess.CompletedProcess(argv, 0, text, "")

    found = pacman_cli.check_updates(run=run, which=lambda _name: "/usr/bin/checkupdates")
    assert found == [("bash", "1-1", "2-1")]
    assert seen["env"]["CHECKUPDATES_DB"] == str(tmp_path / "nxpm" / "checkupdates")
    which = lambda _name: "/usr/bin/checkupdates"
    assert pacman_cli.check_updates(run=completed(2), which=which) == []
    assert pacman_cli.check_updates(run=completed(1), which=which) is None
    assert pacman_cli.check_updates(which=lambda _name: None) is None


def test_preview_reports_download_sizes():
    rows = pacman_cli.preview(["zsh"], run=completed(0, "zsh 5.9-1 2048\nnoise line\n"), which=lambda _name: None)
    assert rows == [("zsh", "5.9-1", 2048)]


# -- the root helper and the session ------------------------------------------


class Follower:
    def __init__(self):
        self.cancelled = threading.Event()
        self.steps = []
        self.flags = []

    def __call__(self, fraction, message):
        self.steps.append((fraction, message))
        if message == "working":
            self.cancelled.set()

    def cancellable(self, flag):
        self.flags.append(flag)


def helper(body):
    script = (
        f"import sys; sys.path.insert(0, {SOURCE!r})\n"
        "from nxpm.privileged import serve\nfrom nxpm.errors import NxpmError\n"
        f"def action(progress, cancelled, cancellable):\n{body}\n"
        "raise SystemExit(serve(action))\n"
    )
    return [sys.executable, "-c", script]


def test_the_helper_reports_progress_and_obeys_cancel():
    follower = Follower()
    body = (
        "    cancellable(True)\n    progress(0.25, 'working')\n"
        "    if not cancelled.wait(20): return\n"
        "    raise NxpmError('cancelled', 'Cancelled. Nothing was changed.')"
    )
    with pytest.raises(NxpmError) as error:
        privileged.run_helper(helper(body), follower)
    assert error.value.code == "cancelled"
    assert follower.steps == [(0.25, "working")]
    assert follower.flags[0] is True and follower.flags[-1] is False


def test_the_helper_passes_its_error_code_on():
    with pytest.raises(NxpmError) as error:
        privileged.run_helper(helper("    raise NxpmError('offline', 'No network.')"), Follower())
    assert (error.value.code, error.value.message) == ("offline", "No network.")


def test_a_refused_authorization_is_not_a_failure_of_the_update():
    with pytest.raises(NxpmError) as error:
        privileged.run_helper([sys.executable, "-c", "raise SystemExit(126)"], Follower())
    assert error.value.code == "authorization-required"


def test_the_helper_finishes_even_if_nobody_is_listening():
    class Gone(io.StringIO):
        def write(self, _text):
            raise BrokenPipeError

    done = []
    status = privileged.serve(lambda progress, *_: (progress(0.5, "x"), done.append(True)), io.StringIO(), Gone())
    assert status == 0 and done == [True]


# -- transactions --------------------------------------------------------------


def test_history_survives_the_process(tmp_path):
    path = tmp_path / "history.json"
    first = TransactionManager(history_file=path)

    def refuse(_transaction, _manager):
        raise NxpmError("offline", "No network.")

    failed = first.submit("install", "pacman:zsh", "pacman", refuse)
    later = TransactionManager(history_file=path)
    assert later.history(5)[0]["error_code"] == "offline"
    assert later.get(failed.id).state == "failed"


def test_a_running_download_can_be_cancelled_and_a_commit_cannot():
    manager = TransactionManager()
    answers = []

    def runner(transaction, owner):
        answers.append(owner.cancel(transaction.id))
        transaction.interruptible = True
        assert transaction.record().cancellable
        answers.append(owner.cancel(transaction.id))
        if transaction.cancel_event.is_set():
            raise NxpmError("cancelled", "Cancelled.")

    done = manager.submit("upgrade-system", "pacman:*", "pacman", runner)
    assert answers == [False, True]
    assert done.state == "cancelled" and done.error == ""


def test_two_processes_never_change_software_at_once(tmp_path):
    path = tmp_path / "history.json"
    inside, release = threading.Event(), threading.Event()
    order = []

    def slow(_transaction, _manager):
        inside.set()
        release.wait(10)
        order.append("first")

    first = threading.Thread(target=TransactionManager(path).submit, args=("install", "a", "nodalia", slow))
    first.start()
    assert inside.wait(10)
    threading.Timer(0.6, release.set).start()
    TransactionManager(path).submit("install", "b", "nodalia", lambda *_: order.append("second"))
    first.join()
    assert order == ["first", "second"]
