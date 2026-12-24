"""pacman itself, for everything that changes official packages.

Updates and installs run the real ``pacman``: hooks, scriptlets, the keyring,
replacements and the log behave exactly as they do in a terminal. Two rules
keep a machine safe:

* a package is only ever installed together with a full upgrade (``-Syu``), so
  there is no partial upgrade;
* downloading happens first, against a private copy of the package databases.
  It can be cancelled, and cancelling leaves the system exactly as it was.

Before writing anything a recovery point is asked for (``nxpm.rollback``).

Looking for updates uses ``checkupdates`` (pacman-contrib), which syncs its own
databases as the user and never touches ``/var/lib/pacman``.
"""

from __future__ import annotations

import collections
import logging
import os
import re
import shutil
import signal
import subprocess
import threading
from contextlib import contextmanager
from pathlib import Path

from nxpm import rollback
from nxpm.errors import NxpmError

log = logging.getLogger("nxpm.pacman")

# The Nodalix updater owns this kernel; see updater/nodalix-system-update.
IGNORED = ("linux-nodalix",)
STAGING_DB = Path("/var/cache/nxpm/staging-db")
_NAME = re.compile(r"^[A-Za-z0-9@_+][A-Za-z0-9@._+-]{0,127}$")
_QUIET = ("--noconfirm", "--noprogressbar", "--color", "never")
_CHECK_TIMEOUT = 180


def check_names(names) -> list[str]:
    """Package names that are safe to hand to pacman, or an error."""

    checked = []
    for name in names:
        # A leading "-" would be read as an option, and "/" picks a repository.
        if not _NAME.fullmatch(name or ""):
            raise NxpmError("invalid-input", "The package name is not valid.")
        checked.append(name)
    return checked


def database_path() -> Path:
    try:
        completed = subprocess.run(["pacman-conf", "DBPath"], capture_output=True, text=True, check=False, timeout=20)
    except (OSError, subprocess.TimeoutExpired):
        return Path("/var/lib/pacman")
    text = completed.stdout.strip() if completed.returncode == 0 else ""
    return Path(text) if text else Path("/var/lib/pacman")


class OutputProgress:
    """Turns pacman's plain output into a fraction and a sentence."""

    def __init__(self, start: float, end: float, *, download_only: bool) -> None:
        self.start = start
        self.end = end
        self.download_only = download_only
        self.total = 0
        self.downloaded = 0
        self.changed = 0
        self.phase = "sync"

    def feed(self, line: str) -> tuple[float, str] | None:
        text = line.strip()
        count = re.match(r"^Packages \((\d+)\)", text)
        if count:
            self.total = int(count.group(1))
            return None
        if text.startswith(":: Synchronizing") and self.download_only:
            return self._at(0.02, "Checking the software sources")
        if text.startswith(":: Retrieving packages"):
            self.phase = "download"
            return self._at(0.1, "Downloading packages")
        if text.startswith(":: Processing package changes"):
            self.phase = "apply"
            return None
        if text.startswith(":: Running post-transaction hooks"):
            self.phase = "hooks"
            return self._at(0.93 if not self.download_only else 1.0, "Finishing the installation")
        if self.phase == "download" and text.endswith(" downloading..."):
            self.downloaded += 1
            share = 0.1 + (0.8 if self.download_only else 0.3) * self._part(self.downloaded - 1)
            return self._at(share, self._counted("Downloading packages", self.downloaded))
        if self.download_only:
            return None
        if text.startswith("checking keyring") or text.startswith("checking package integrity"):
            return self._at(0.45, "Checking signatures")
        if text.startswith("checking for file conflicts") or text.startswith("checking available disk space"):
            return self._at(0.5, "Checking the system")
        change = re.match(r"^(upgrading|installing|reinstalling|downgrading|removing) (\S+?)\.\.\.$", text)
        if change and self.phase == "apply":
            self.changed += 1
            verb = {"upgrading": "Updating", "removing": "Removing"}.get(change.group(1), "Installing")
            message = self._counted(f"{verb} {change.group(2)}", self.changed)
            return self._at(0.55 + 0.37 * self._part(self.changed - 1), message)
        hook = re.match(r"^\((\d+)/(\d+)\) (.+?)(\.\.\.)?$", text)
        if hook and self.phase == "hooks":
            done, total = int(hook.group(1)), max(int(hook.group(2)), 1)
            return self._at(0.93 + 0.06 * min(done / total, 1.0), hook.group(3))
        return None

    def _part(self, done: int) -> float:
        if self.total <= 0:
            return 0.5
        return min(done / self.total, 1.0)

    def _counted(self, message: str, number: int) -> str:
        if self.total <= 0:
            return message
        return f"{message} ({min(number, self.total)} of {self.total})"

    def _at(self, share: float, message: str) -> tuple[float, str]:
        return (self.start + (self.end - self.start) * share, message)


def classify_failure(lines) -> NxpmError:
    """A stable error code for what pacman said when it failed."""

    text = "\n".join(lines)
    errors = [line.strip() for line in lines if line.strip().startswith("error:")]
    detail = " ".join(errors[-3:]) or (lines[-1].strip() if lines else "pacman failed.")
    broken = [line.strip().lstrip(": ") for line in lines if "breaks dependency" in line]
    if broken:
        detail = f"{detail}: {'; '.join(broken[:3])}"
    if "unable to lock database" in text:
        return NxpmError("busy", "Another package manager is using the system databases.")
    offline = (
        "Could not resolve host",
        "failed retrieving file",
        "failed to retrieve some files",
        "failed to synchronize all databases",
        "download library error",
    )
    if any(mark in text for mark in offline):
        return NxpmError("offline", f"The packages could not be downloaded. {detail}")
    if "target not found" in text:
        return NxpmError("not-found", detail)
    return NxpmError("failed", detail)


def _run(argv: list[str], parser: OutputProgress, progress, cancelled: threading.Event | None) -> None:
    """Run one pacman command, reporting progress. ``cancelled`` stops it while set."""

    environment = dict(os.environ, LC_ALL="C")
    # Into a pipe pacman buffers its output, and every step would arrive at the end.
    if shutil.which("stdbuf"):
        argv = ["stdbuf", "-oL", "-eL", *argv]
    try:
        process = subprocess.Popen(
            argv,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            errors="replace",
            env=environment,
            # A Ctrl+C in the caller's terminal must not reach a running transaction.
            start_new_session=True,
        )
    except FileNotFoundError as exc:
        raise NxpmError("unsupported", "pacman is not available on this system.") from exc
    finished = threading.Event()
    interrupted = threading.Event()

    def interrupt_when_asked() -> None:
        while not finished.wait(0.2):
            if cancelled.is_set():
                interrupted.set()
                # pacman removes its lock and exits on SIGINT.
                process.send_signal(signal.SIGINT)
                return

    watcher = None
    if cancelled is not None:
        watcher = threading.Thread(target=interrupt_when_asked, daemon=True)
        watcher.start()
    tail: collections.deque[str] = collections.deque(maxlen=60)
    try:
        for line in process.stdout:
            tail.append(line.rstrip("\n"))
            step = parser.feed(line)
            if step is not None:
                progress(*step)
        code = process.wait()
    finally:
        finished.set()
        if watcher is not None:
            watcher.join()
        process.stdout.close()
    if interrupted.is_set() and code != 0:
        raise NxpmError("cancelled", "Cancelled. Nothing was changed.")
    if code != 0:
        raise classify_failure(list(tail))


@contextmanager
def _stay_awake():
    """Hold off sleep and shutdown while packages are being written, if logind allows it."""

    try:
        inhibitor = subprocess.Popen(
            [
                "systemd-inhibit", "--what=sleep:shutdown", "--who=NXPM",
                "--why=Installing updates", "--mode=block", "sleep", "infinity",
            ],
            stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
            start_new_session=True,
        )
    except OSError:
        inhibitor = None
    try:
        yield
    finally:
        if inhibitor is not None:
            # The whole group: systemd-inhibit and the sleep it started.
            try:
                os.killpg(inhibitor.pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
            inhibitor.wait()


def _prepare_staging(staging: Path, database: Path) -> None:
    """A private database folder that sees the same installed packages."""

    staging.mkdir(parents=True, exist_ok=True)
    # pacman downloads as an unprivileged user, which has to get through.
    for folder in (staging.parent, staging):
        folder.chmod(0o755)
    link = staging / "local"
    local = database / "local"
    if link.is_symlink() and os.readlink(link) == str(local):
        return
    if link.is_symlink() or link.is_file():
        link.unlink()
    elif link.is_dir():
        shutil.rmtree(link)
    link.symlink_to(local)


def apply_packages(
    targets,
    progress,
    cancelled: threading.Event | None = None,
    cancellable=lambda _flag: None,
    *,
    staging: Path = STAGING_DB,
    database: Path | None = None,
) -> None:
    """Upgrade the system and install ``targets`` with it. Needs root.

    ``progress(fraction, message)`` is called as pacman works. While
    ``cancellable(True)`` holds, setting ``cancelled`` stops without changes.
    """

    names = check_names(targets)
    ignore = [f"--ignore={name}" for name in IGNORED]
    selection = ["--needed", "--", *names] if names else []
    _prepare_staging(staging, database or database_path())
    cancelled = cancelled or threading.Event()
    progress(0.01, "Checking the software sources")
    cancellable(True)
    try:
        _run(
            ["pacman", "-Syuw", *_QUIET, "--dbpath", str(staging), *ignore, *selection],
            OutputProgress(0.0, 0.5, download_only=True),
            progress,
            cancelled,
        )
    finally:
        cancellable(False)
    if cancelled.is_set():
        raise NxpmError("cancelled", "Cancelled. Nothing was changed.")
    progress(0.5, "Saving a recovery point")
    rollback.recovery_point()
    progress(0.5, "Installing")
    # From here the transaction is not interrupted: stopping pacman half way
    # through is how systems break.
    with _stay_awake():
        _run(
            ["pacman", "-Syu", *_QUIET, *ignore, *selection],
            OutputProgress(0.5, 1.0, download_only=False),
            progress,
            None,
        )
    progress(1.0, "Installed" if names else "System update finished")


def undo_change(change_id: str, progress) -> None:
    """Put back the versions from before one pacman transaction. Needs root."""

    change = rollback.find_change(change_id)
    plan = rollback.plan_undo(change, rollback.installed_versions(), rollback.cache_directories())
    rollback.check_dependents(plan)
    progress(0.02, "Saving a recovery point")
    rollback.recovery_point()
    with _stay_awake():
        if plan.restore and plan.remove:
            _remove_then_restore(plan, progress)
        elif plan.restore:
            _pacman(["-U"], map(str, plan.restore), (0.05, 1.0), progress)
        elif plan.remove:
            _pacman(["-R"], check_names(plan.remove), (0.05, 1.0), progress)
    progress(1.0, "The change was undone")


def _pacman(operation: list[str], targets, span: tuple[float, float], progress) -> None:
    argv = ["pacman", *operation, *_QUIET, "--", *targets]
    _run(argv, OutputProgress(*span, download_only=False), progress, None)


def _remove_then_restore(plan, progress) -> None:
    """What was added goes first: it can require the newer versions, or conflict
    with what returns. ``check_dependents`` made sure nothing else needs it, so
    its own dependencies are not checked. The second step checks everything."""

    before = {change.id for change in rollback.read_changes(limit=10_000)}
    try:
        _pacman(["-Rdd"], check_names(plan.remove), (0.05, 0.3), progress)
        try:
            _pacman(["-U"], map(str, plan.restore), (0.3, 1.0), progress)
        except NxpmError as error:
            _put_back(plan, progress)
            raise NxpmError(error.code, f"Cannot undo, so nothing was changed. {error.message}") from error
    finally:
        new = [change.id for change in rollback.read_changes(limit=10_000) if change.id not in before]
        rollback.join_changes(new[::-1])


def _put_back(plan, progress) -> None:
    names = ", ".join(plan.remove)
    failure = f"The undo failed and these packages are now removed: {names}. Install them again."
    if len(plan.reinstall) != len(plan.remove):
        raise NxpmError("failed", failure)
    try:
        _pacman(["-U"], map(str, plan.reinstall), (0.3, 1.0), progress)
    except NxpmError as error:
        raise NxpmError("failed", f"{failure} {error.message}") from error


def checkupdates_database() -> Path:
    base = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache")
    return base / "nxpm" / "checkupdates"


def check_updates(run=subprocess.run, which=shutil.which) -> list[tuple[str, str, str]] | None:
    """``(name, installed, available)`` from freshly synced private databases.

    Returns None when that cannot be done (no pacman-contrib, offline), so the
    caller can fall back to what the system last synced.
    """

    if which("checkupdates") is None:
        return None
    database = checkupdates_database()
    database.parent.mkdir(parents=True, exist_ok=True)
    environment = dict(os.environ, LC_ALL="C", CHECKUPDATES_DB=str(database))
    try:
        completed = run(
            ["checkupdates", "--nocolor"],
            capture_output=True,
            text=True,
            check=False,
            timeout=_CHECK_TIMEOUT,
            env=environment,
        )
    except (OSError, subprocess.TimeoutExpired) as exc:
        log.warning("checkupdates did not finish: %s", exc)
        return None
    if completed.returncode == 2:
        return []
    if completed.returncode != 0:
        log.warning("checkupdates failed: %s", (completed.stderr or "").strip())
        return None
    found = []
    for line in completed.stdout.splitlines():
        match = re.match(r"^(\S+) (\S+) -> (\S+)$", line.strip())
        if match and match.group(1) not in IGNORED:
            found.append((match.group(1), match.group(2), match.group(3)))
    return found


def preview(targets, run=subprocess.run, which=shutil.which, synced: bool | None = None) -> list[tuple[str, str, int]]:
    """``(name, version, download bytes)`` of what installing ``targets`` would fetch.

    With no targets, what a system update would fetch. Changes nothing.
    ``synced`` says the private databases were just refreshed (or could not be).
    """

    names = check_names(targets)
    database: list[str] = []
    if synced is None:
        synced = check_updates(run=run, which=which) is not None
    if synced:
        database = ["--dbpath", str(checkupdates_database())]
    argv = [
        "pacman", "-Su", "--print", "--print-format", "%n %v %s", "--color", "never", *database,
        *[f"--ignore={name}" for name in IGNORED],
    ]
    if names:
        argv += ["--needed", "--", *names]
    try:
        completed = run(
            argv, capture_output=True, text=True, check=False, timeout=_CHECK_TIMEOUT,
            env=dict(os.environ, LC_ALL="C"),
        )
    except (OSError, subprocess.TimeoutExpired) as exc:
        raise NxpmError("failed", "pacman could not work out what would change.") from exc
    if completed.returncode != 0:
        raise classify_failure((completed.stderr or completed.stdout or "").splitlines())
    rows = []
    for line in completed.stdout.splitlines():
        parts = line.split(" ")
        if len(parts) == 3 and parts[2].isdigit() and _NAME.fullmatch(parts[0]):
            rows.append((parts[0], parts[1], int(parts[2])))
    return rows
