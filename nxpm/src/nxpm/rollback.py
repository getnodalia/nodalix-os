"""Going back after a change.

``/var/log/pacman.log`` is the record: it covers every transaction, whether the
Nodalix updater, NXPM or a terminal made it, and only root can write it. Undoing
one reinstalls the previous versions from pacman's package cache and removes what
that transaction added. It is refused, with nothing changed, when a package has
moved on since or its old file is no longer in the cache.

Undoing takes two pacman transactions when something has to be removed as well
as reinstalled. A line NXPM adds to the log joins them, so that undoing the undo
brings back the whole previous state.

Before any change NXPM also asks ``nodalix-recovery`` for a system snapshot, the
same opt-in one the Nodalix updater takes.
"""

from __future__ import annotations

import glob
import json
import logging
import os
import re
import subprocess
import time
from dataclasses import dataclass, field
from pathlib import Path

from nxpm.errors import NxpmError

log = logging.getLogger("nxpm.rollback")

PACMAN_LOG = Path("/var/log/pacman.log")
CACHE_DIRS = (Path("/var/cache/pacman/pkg"),)
RECOVERY = Path("/usr/bin/nodalix-recovery")
_LINE = re.compile(r"^\[([0-9T:+-]{16,32})\] \[ALPM\] (.*)$")
_JOINED = re.compile(r"^\[[0-9T:+-]{16,32}\] \[NXPM\] joined (.+)$")
_MOVED = re.compile(r"^(upgraded|downgraded) (\S+) \((\S+) -> (\S+)\)$")
_ONE = re.compile(r"^(installed|removed) (\S+) \((\S+)\)$")
_ID = re.compile(r"^[0-9T:+-]{16,32}(#\d{1,4})?$")
# A log of years is still far smaller than this.
_LOG_LIMIT = 32 * 1024 * 1024


@dataclass(eq=False)
class Change:
    id: str
    time: str
    # (name, version before, version after); "" means not installed.
    packages: list[tuple[str, str, str]] = field(default_factory=list)
    completed: bool = False

    def summary(self) -> str:
        counts = (
            (sum(1 for _n, old, new in self.packages if old and new), "updated"),
            (sum(1 for _n, old, _new in self.packages if not old), "installed"),
            (sum(1 for _n, _old, new in self.packages if not new), "removed"),
        )
        return ", ".join(f"{number} {word}" for number, word in counts if number) or "nothing"


@dataclass
class Plan:
    change: Change
    restore: list[Path]
    remove: list[str]
    # Cached files of what gets removed, to put it back if reinstalling fails.
    reinstall: list[Path] = field(default_factory=list)


def read_changes(path: Path = PACMAN_LOG, limit: int = 20) -> list[Change]:
    """The latest pacman transactions, newest first."""

    try:
        with path.open("rb") as handle:
            handle.seek(0, os.SEEK_END)
            handle.seek(max(handle.tell() - _LOG_LIMIT, 0))
            text = handle.read().decode("utf-8", errors="replace")
    except FileNotFoundError:
        return []
    except OSError as exc:
        raise NxpmError("failed", f"The pacman log could not be read: {exc}") from exc
    changes: list[Change] = []
    seen: dict[str, int] = {}
    current: Change | None = None
    for line in text.splitlines():
        match = _LINE.match(line)
        if match is None:
            if joined := _JOINED.match(line):
                changes = _join(changes, joined.group(1).split())
            continue
        stamp, message = match.groups()
        if message == "transaction started":
            seen[stamp] = seen.get(stamp, 0) + 1
            identifier = stamp if seen[stamp] == 1 else f"{stamp}#{seen[stamp]}"
            current = Change(identifier, stamp)
            changes.append(current)
        elif current is None:
            continue
        elif message == "transaction completed":
            current.completed = True
            current = None
        elif moved := _MOVED.match(message):
            current.packages.append((moved.group(2), moved.group(3), moved.group(4)))
        elif one := _ONE.match(message):
            kind, name, version = one.groups()
            old, new = ("", version) if kind == "installed" else (version, "")
            current.packages.append((name, old, new))
    changes = [change for change in changes if change.packages]
    changes.reverse()
    return changes[: max(limit, 0)]


def _join(changes: list[Change], identifiers: list[str]) -> list[Change]:
    """Make one change of several, keeping where each package started and ended."""

    parts = [change for change in changes if change.id in identifiers]
    if len(parts) < 2:
        return changes
    versions: dict[str, tuple[str, str]] = {}
    for part in parts:
        for name, old, new in part.packages:
            versions[name] = (versions.get(name, (old, ""))[0], new)
    first = parts[0]
    first.packages = [(name, old, new) for name, (old, new) in versions.items() if old != new]
    first.completed = all(part.completed for part in parts)
    return [change for change in changes if change is first or change not in parts]


def join_changes(identifiers: list[str], path: Path = PACMAN_LOG) -> None:
    """Record that these transactions were one change. Needs root."""

    if len(identifiers) < 2:
        return
    line = f"[{time.strftime('%Y-%m-%dT%H:%M:%S%z')}] [NXPM] joined {' '.join(identifiers)}\n"
    try:
        with path.open("a", encoding="utf-8") as handle:
            handle.write(line)
    except OSError as exc:
        log.warning("The pacman log could not be written: %s", exc)


def find_change(identifier: str = "", path: Path = PACMAN_LOG) -> Change:
    """The transaction ``identifier`` names, or the latest one."""

    if identifier and not _ID.fullmatch(identifier):
        raise NxpmError("invalid-input", "That is not the id of a system change.")
    changes = read_changes(path, limit=10_000)
    if not identifier:
        if not changes:
            raise NxpmError("not-found", "pacman has not changed anything yet.")
        return changes[0]
    for change in changes:
        if change.id == identifier:
            return change
    raise NxpmError("not-found", "pacman's log has no change with that id.")


def installed_versions(run=subprocess.run) -> dict[str, str]:
    try:
        completed = run(["pacman", "-Q"], capture_output=True, text=True, check=False, timeout=60)
    except (OSError, subprocess.TimeoutExpired) as exc:
        raise NxpmError("failed", "pacman could not list what is installed.") from exc
    if completed.returncode != 0:
        raise NxpmError("failed", "pacman could not list what is installed.")
    pairs = (line.split() for line in completed.stdout.splitlines())
    return {pair[0]: pair[1] for pair in pairs if len(pair) == 2}


def cached_package(name: str, version: str, caches=CACHE_DIRS) -> Path | None:
    for cache in caches:
        # name-version-arch.pkg.tar.zst: the arch has no "-", so this cannot
        # match another package or a later release of this version.
        pattern = os.path.join(glob.escape(str(cache)), glob.escape(f"{name}-{version}-") + "*.pkg.tar.*")
        for found in sorted(glob.glob(pattern)):
            arch = os.path.basename(found)[len(name) + len(version) + 2 :].split(".pkg.tar.")[0]
            if "-" not in arch and not found.endswith((".sig", ".part")):
                return Path(found)
    return None


def cache_directories(run=subprocess.run) -> tuple[Path, ...]:
    try:
        completed = run(["pacman-conf", "CacheDir"], capture_output=True, text=True, check=False, timeout=20)
    except (OSError, subprocess.TimeoutExpired):
        return CACHE_DIRS
    found = tuple(Path(line) for line in completed.stdout.split("\n") if line.startswith("/"))
    return found if completed.returncode == 0 and found else CACHE_DIRS


def plan_undo(change: Change, installed: dict[str, str], caches=CACHE_DIRS) -> Plan:
    """What undoing ``change`` means now, or why it cannot be done."""

    moved_on = [name for name, _old, new in change.packages if installed.get(name, "") != new]
    if moved_on:
        raise NxpmError(
            "failed",
            f"Cannot undo: these packages changed again afterwards: {_some(moved_on)}. Undo the later change first.",
        )
    restore: list[Path] = []
    remove: list[str] = []
    missing: list[str] = []
    for name, old, _new in change.packages:
        if not old:
            remove.append(name)
            continue
        package = cached_package(name, old, caches)
        if package is None:
            missing.append(f"{name} {old}")
        else:
            restore.append(package)
    if missing:
        raise NxpmError(
            "not-found",
            f"Cannot undo: the previous version is no longer in the package cache: {_some(missing)}. "
            "A recovery point, if you have one, can still take the system back.",
        )
    reinstall = [
        package
        for name, old, new in change.packages
        if not old and (package := cached_package(name, new, caches)) is not None
    ]
    return Plan(change, restore, remove, reinstall)


def check_dependents(plan: Plan, run=subprocess.run) -> None:
    """Refuse to remove what something outside this change has come to need."""

    if not plan.remove:
        return
    environment = dict(os.environ, LC_ALL="C")
    try:
        completed = run(
            ["pacman", "-R", "--print", "--color", "never", "--", *plan.remove],
            capture_output=True,
            text=True,
            check=False,
            timeout=120,
            env=environment,
        )
    except (OSError, subprocess.TimeoutExpired) as exc:
        raise NxpmError("failed", "pacman could not check what depends on these packages.") from exc
    if completed.returncode == 0:
        return
    output = f"{completed.stdout}\n{completed.stderr}"
    # What goes back to an older version may need them now; it will not afterwards.
    going_back = {name for name, old, _new in plan.change.packages if old}
    needed = sorted({name for name in re.findall(r"breaks dependency .* required by (\S+)", output)} - going_back)
    if needed:
        raise NxpmError(
            "failed",
            f"Cannot undo: something installed since needs what this change added: {_some(needed)}.",
        )
    if "breaks dependency" not in output:
        raise NxpmError("failed", f"pacman cannot remove what this change added. {output.strip()[-500:]}")


def _some(names: list[str]) -> str:
    shown = ", ".join(names[:5])
    return f"{shown} and {len(names) - 5} more" if len(names) > 5 else shown


def recovery_point(run=subprocess.run, command: Path = RECOVERY) -> None:
    """Take Nodalix's snapshot before changing the system.

    It does nothing when the person has not turned protection on. When it is on
    and cannot be taken, the change does not happen, as with the updater.
    """

    if not command.is_file():
        return
    completed = run([str(command), "pre-update"], capture_output=True, text=True, check=False)
    if completed.returncode == 0:
        return
    lines = (completed.stdout or "").strip().splitlines()
    try:
        reason = str(json.loads(lines[-1])["error"])
    except (IndexError, ValueError, KeyError, TypeError):
        reason = (completed.stderr or completed.stdout or "").strip()[-500:]
    raise NxpmError("failed", f"No recovery point could be made, so nothing was changed. {reason}")
