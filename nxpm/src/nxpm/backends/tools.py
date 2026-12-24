"""Command line tools and system programs, from the official repositories.

The catalogue (``tools.json``) names what people usually install from a
terminal. Listing runs as the user. Installing and removing run as root through
polkit, and take a catalogue id only: the package names come from the
root-owned catalogue, never from the caller.

Arch does not support partial upgrades, so an install is one pacman transaction
that also brings the rest of the system up to date, the same one NXPM runs for
any official package (``pacman_cli.apply_packages``).
"""

from __future__ import annotations

import json
import os
import re
import subprocess
from pathlib import Path

from nxpm import pacman_cli
from nxpm.errors import NxpmError
from nxpm.model import Package, parse_package_id

SYSTEM_CATALOG = "/usr/share/nodalix/tools.json"
PACMAN = "/usr/bin/pacman"
SYSTEMCTL = "/usr/bin/systemctl"
GROUPS = ("ai", "code", "terminal", "containers", "media", "network")
_SLUG = re.compile(r"^[a-z0-9][a-z0-9-]{0,40}$")
_PACKAGE = re.compile(r"^[a-z0-9][a-z0-9@._+-]{0,80}$")
_UNIT = re.compile(r"^[a-z0-9][a-z0-9@_-]{0,60}\.(service|socket|timer)$")


def catalog_location() -> Path:
    override = os.environ.get("NXPM_TOOLS_CATALOG")
    if override:
        return Path(override)
    system = Path(SYSTEM_CATALOG)
    if system.is_file():
        return system
    return Path(__file__).resolve().parents[3] / "share" / "tools.json"


def load_entries(path: Path | None = None) -> dict[str, dict]:
    """The catalogue entries that are well formed, by slug."""

    try:
        data = json.loads((path or catalog_location()).read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError, UnicodeError):
        return {}
    rows = data.get("tools") if isinstance(data, dict) else None
    entries: dict[str, dict] = {}
    for row in rows if isinstance(rows, list) else []:
        if not isinstance(row, dict):
            continue
        slug = str(row.get("id") or "")
        packages = row.get("packages")
        enable = str(row.get("enable") or "")
        if not (_SLUG.match(slug) and isinstance(packages, list) and packages):
            continue
        if not all(isinstance(name, str) and _PACKAGE.match(name) for name in packages):
            continue
        if enable and not _UNIT.match(enable):
            continue
        entries[slug] = {
            "id": slug,
            "name": str(row.get("name") or slug),
            "summary": str(row.get("summary") or ""),
            "group": str(row.get("group") or ""),
            "command": str(row.get("command") or ""),
            "note": str(row.get("note") or ""),
            "packages": list(packages),
            "enable": enable,
        }
    return entries


def _query(run, pacman: str, *arguments: str) -> str:
    try:
        done = run(
            [pacman, *arguments],
            capture_output=True,
            text=True,
            check=False,
            env={**os.environ, "LC_ALL": "C"},
            timeout=60,
        )
    except (OSError, subprocess.TimeoutExpired) as exc:
        raise NxpmError("failed", f"pacman could not be asked: {exc}") from exc
    if done.returncode != 0:
        raise NxpmError("failed", (done.stderr or "pacman could not be asked.").strip())
    return done.stdout


def _installed(run, pacman: str) -> dict[str, str]:
    """Installed package versions, by name."""

    pairs = (line.split() for line in _query(run, pacman, "-Q").splitlines())
    return {pair[0]: pair[1] for pair in pairs if len(pair) >= 2}


def _available(run, pacman: str) -> dict[str, str]:
    """Versions the configured repositories offer, by name; the first repository wins."""

    found: dict[str, str] = {}
    for line in _query(run, pacman, "-Sl").splitlines():
        parts = line.split()
        if len(parts) >= 3:
            found.setdefault(parts[1], parts[2])
    return found


class ToolsBackend:
    source = "tool"

    def __init__(self, catalog: Path | None = None, run=subprocess.run, pacman: str = PACMAN) -> None:
        self._catalog = catalog
        self._run = run
        self._pacman = pacman

    def list_catalog(self) -> list[Package]:
        """Every tool this system can install, installed or not."""

        entries = load_entries(self._catalog or catalog_location())
        installed = _installed(self._run, self._pacman)
        available = _available(self._run, self._pacman)
        found = []
        for entry in entries.values():
            present = all(name in installed for name in entry["packages"])
            # A tool from a repository this computer does not use is not offered.
            if not present and not all(name in available or name in installed for name in entry["packages"]):
                continue
            first = entry["packages"][0]
            found.append(
                Package(
                    id=f"tool:{entry['id']}",
                    name=entry["name"],
                    source="tool",
                    summary=entry["summary"],
                    version=installed.get(first, "") if present else "",
                    available_version=available.get(first, ""),
                    kind="tool",
                    installed=present,
                    icon_name=entry["id"],
                    risk="medium",
                )
            )
        return found

    # Installed packages and their updates are already listed by the pacman source.
    def search(self, query: str) -> list[Package]:
        return []

    def list_installed(self) -> list[Package]:
        return []

    def list_updates(self) -> list[Package]:
        return []

    def details(self, package_id: str) -> Package:
        for package in self.list_catalog():
            if package.id == package_id:
                return package
        raise NxpmError("not-found", "That tool is not in the catalogue.")


def privileged_change(
    operation: str,
    package_id: str,
    catalog: Path = Path(SYSTEM_CATALOG),
    run=subprocess.run,
    *,
    progress=None,
    cancelled=None,
    cancellable=None,
) -> int:
    """Install or remove one catalogue tool. Runs as root."""

    if os.geteuid() != 0:
        raise NxpmError("authorization-required", "Changing system tools needs administrator authorization.")
    source, slug = parse_package_id(package_id)
    entry = load_entries(catalog).get(slug) if source == "tool" else None
    if entry is None:
        raise NxpmError("not-found", "That tool is not in the catalogue.")
    unit = entry["enable"]
    if operation == "install":
        # Raises when pacman fails or the download is cancelled, and nothing is enabled.
        pacman_cli.apply_packages(
            entry["packages"],
            progress or (lambda _fraction, _message: None),
            cancelled,
            cancellable or (lambda _flag: None),
        )
        return run([SYSTEMCTL, "enable", "--now", unit], check=False).returncode if unit else 0
    if operation != "remove":
        raise NxpmError("unsupported", "That operation is not available for tools.")
    present = _installed(run, PACMAN)
    packages = [name for name in entry["packages"] if name in present]
    if not packages:
        raise NxpmError("not-found", "That tool is not installed.")
    enabled = bool(unit) and run([SYSTEMCTL, "is-enabled", "--quiet", unit], check=False).returncode == 0
    if enabled:
        run([SYSTEMCTL, "disable", "--now", unit], check=False)
    # pacman refuses when something else still needs one of them.
    code = run([PACMAN, "-Rs", "--noconfirm", "--", *packages], check=False).returncode
    if code != 0 and enabled:
        run([SYSTEMCTL, "enable", "--now", unit], check=False)
    return code
