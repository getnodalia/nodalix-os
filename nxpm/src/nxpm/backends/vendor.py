"""Official apps of other makers that Flathub does not carry.

The catalogue (``vendor-apps.json``) names each program, the vendor's signed
apt repository and the package in it. NXPM unpacks the package into
``~/Applications/vendor/<id>/<version>``, points ``current`` at it and writes
the menu entry from the one the vendor ships, so links such as ``claude://``
keep opening the program. Nothing is installed into the system, no maintainer
script runs, and the program is removed by deleting that folder.

An entry with ``command`` is a terminal program: instead of a menu entry it
gets a small launcher of that name in ``~/.local/bin``.

These programs are built for Debian and Ubuntu. NXPM installs what the vendor
publishes; the Store says so where the vendor does not support this system.
"""

from __future__ import annotations

import json
import os
import re
import shlex
import shutil
import subprocess
import time
from pathlib import Path

from nxpm import aptrepo
from nxpm.applications import (
    applications_dir,
    data_home,
    desktop_exec_escape,
    desktop_path,
    load_catalog,
    remove_tree,
    update_catalog,
)
from nxpm.errors import NxpmError
from nxpm.model import Package, parse_package_id
from nxpm.updates_appimage import _opener

SYSTEM_CATALOG = "/usr/share/nodalix/vendor-apps.json"
CACHE_SECONDS = 3600
_SLUG = re.compile(r"^[a-z0-9][a-z0-9-]{0,40}$")
_NAME = re.compile(r"^[a-z0-9][a-z0-9+.-]{1,80}$")
_FINGERPRINT = re.compile(r"^[0-9A-F]{40}$")
_PROGRAM = re.compile(r"^(usr|opt)/[A-Za-z0-9._+ /-]{1,200}$")
_COMMAND = re.compile(r"^[a-z0-9][a-z0-9._-]{0,40}$")
_VARIABLE = re.compile(r"^[A-Z][A-Z0-9_]{0,60}$")
_BROWSER_TYPES = {"x-scheme-handler/http", "x-scheme-handler/https", "text/html", "application/xhtml+xml"}
_KEPT_KEYS = ("Name", "GenericName", "Comment", "MimeType", "StartupWMClass", "Categories", "Keywords")


def catalog_location() -> Path:
    override = os.environ.get("NXPM_VENDOR_CATALOG")
    if override:
        return Path(override)
    system = Path(SYSTEM_CATALOG)
    if system.is_file():
        return system
    return Path(__file__).resolve().parents[3] / "share" / "vendor-apps.json"


def load_entries(path: Path | None = None) -> dict[str, dict]:
    """The catalogue entries that are well formed, by slug."""

    try:
        data = json.loads((path or catalog_location()).read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError, UnicodeError):
        return {}
    rows = data.get("apps") if isinstance(data, dict) else None
    entries: dict[str, dict] = {}
    for row in rows if isinstance(rows, list) else []:
        if not isinstance(row, dict):
            continue
        slug = str(row.get("id") or "")
        apt = row.get("apt")
        if not (_SLUG.match(slug) and isinstance(apt, dict)):
            continue
        url = str(apt.get("url") or "").rstrip("/")
        key_url = str(apt.get("key") or "")
        fingerprint = str(apt.get("fingerprint") or "").replace(" ", "").upper()
        package = str(apt.get("package") or "")
        program = str(row.get("program") or "")
        if not (url.startswith("https://") and key_url.startswith("https://")):
            continue
        if not (_FINGERPRINT.match(fingerprint) and _NAME.match(package)):
            continue
        if program and (not _PROGRAM.match(program) or ".." in program.split("/")):
            continue
        command = str(row.get("command") or "")
        if command and not _COMMAND.match(command):
            continue
        env = row.get("env") or {}
        if not (isinstance(env, dict) and all(_VARIABLE.match(str(name)) for name in env)):
            continue
        entries[slug] = {
            "id": slug,
            "name": str(row.get("name") or slug),
            "vendor": str(row.get("vendor") or ""),
            "summary": str(row.get("summary") or ""),
            "note": str(row.get("note") or ""),
            "package": package,
            "program": program,
            "command": command,
            "env": {str(name): str(value) for name, value in env.items()},
            "repository": aptrepo.Repository(
                url=url,
                key_url=key_url,
                fingerprint=fingerprint,
                suite=str(apt.get("suite") or "stable"),
                component=str(apt.get("component") or "main"),
                architecture=str(apt.get("architecture") or "amd64"),
            ),
        }
    return entries


def vendor_dir() -> Path:
    path = applications_dir() / "vendor"
    path.mkdir(parents=True, exist_ok=True)
    return path


class VendorBackend:
    source = "vendor"

    def __init__(self, catalog: Path | None = None, opener=None, clock=time.monotonic) -> None:
        self._catalog = catalog
        self._opener = opener
        self._clock = clock
        self._latest: dict[str, tuple[float, aptrepo.Candidate]] = {}

    # -- listing -----------------------------------------------------------

    def search(self, query: str) -> list[Package]:
        needle = query.casefold()
        return [
            package
            for package in self.list_catalog()
            if needle in package.name.casefold()
            or needle in package.id.casefold()
            or needle in package.summary.casefold()
        ]

    def list_catalog(self) -> list[Package]:
        """Every vendor program, installed or not. Offline: uses what is cached."""

        return [self._package(entry, self._cached(entry)) for entry in self._entries().values()]

    def list_installed(self) -> list[Package]:
        return [package for package in self.list_catalog() if package.installed]

    def list_updates(self) -> list[Package]:
        found = []
        for slug, entry in self._entries().items():
            if self._record(slug) is None:
                continue
            package = self._package(entry, self._candidate(entry, quiet=True))
            if package.update:
                found.append(package)
        return found

    def details(self, package_id: str) -> Package:
        entry = self._entry(_slug(package_id))
        return self._package(entry, self._candidate(entry, quiet=True))

    # -- changes -----------------------------------------------------------

    def apply(self, package_id: str, operation: str, progress) -> None:
        slug = _slug(package_id)
        if operation == "remove":
            # Removing works even for a program that has left the catalogue.
            self._remove(slug)
            progress(1.0, "Removed from Applications")
            return
        entry = self._entry(slug)
        if operation == "install" and self._record(slug) is not None:
            raise NxpmError("failed", "That application is already installed.")
        if operation == "update" and self._record(slug) is None:
            raise NxpmError("not-found", "That application is not installed.")
        if operation not in {"install", "update"}:
            raise NxpmError("unsupported", "That operation is not available for vendor applications.")
        self._install(entry, operation, progress)

    def _install(self, entry: dict, operation: str, progress) -> None:
        slug = entry["id"]
        progress(0.02, "Checking the vendor's signature")
        candidate = self._candidate(entry, quiet=False)
        record = self._record(slug)
        if record is not None:
            order = aptrepo.compare_versions(candidate.version, str(record.get("version") or ""))
            if order <= 0:
                # Never go back to an older version, even if the repository offers one.
                progress(1.0, "Already up to date")
                return
        if entry["command"]:
            # Fail before downloading if the name is already someone else's.
            _refuse_taken(entry)
        home = vendor_dir() / slug
        home.mkdir(parents=True, exist_ok=True)
        folder = home / _folder_name(candidate.version)
        partial = home / "download.partial"
        staging = home / "unpacking"
        partial.unlink(missing_ok=True)
        if staging.exists():
            remove_tree(staging, home)
        try:
            progress(0.05, f"Downloading {entry['name']} {candidate.version}")
            aptrepo.download(
                candidate,
                partial,
                self._opener or _opener(),
                lambda part: progress(0.05 + part * 0.75, ""),
            )
            progress(0.82, "Unpacking")
            aptrepo.unpack(partial, staging)
            program = _find_program(staging, entry)
            if folder.exists():
                remove_tree(folder, home)
            staging.rename(folder)
        finally:
            partial.unlink(missing_ok=True)
            if staging.exists():
                remove_tree(staging, home)
        _point(home / "current", folder.name)
        if entry["command"]:
            progress(0.95, "Adding the command")
            _write_command(entry, home / "current", program)
        else:
            progress(0.95, "Adding it to the menu")
            _write_entry(entry, home / "current", program)
        data = {
            "name": entry["name"],
            "format": "vendor",
            "summary": entry["summary"],
            "origin": "vendor",
            "slug": slug,
            "version": candidate.version,
            "program": program,
            "command": entry["command"],
        }
        update_catalog(lambda catalog: catalog["apps"].__setitem__(_key(slug), data))
        # The version that was running can still be open; older ones are dropped next time.
        for old in home.iterdir():
            if old.is_dir() and not old.is_symlink() and old.name not in {folder.name, _previous(record)}:
                remove_tree(old, home)
        progress(1.0, "Installed" if operation == "install" else "Updated")

    def _remove(self, slug: str) -> None:
        record = self._record(slug)
        if record is None:
            raise NxpmError("not-found", "That application is not installed.")
        command = str(record.get("command") or "")
        if _COMMAND.match(command) and _is_ours(command_path(command), slug):
            command_path(command).unlink()
        root = vendor_dir()
        home = root / slug
        if home.exists():
            current = home / "current"
            if current.is_symlink():
                current.unlink()
            remove_tree(home, root)
        for menu in (desktop_path(_key(slug)), _handler_path(slug)):
            menu.unlink(missing_ok=True)
        update_catalog(lambda catalog: catalog["apps"].pop(_key(slug), None))
        _refresh_menu()

    # -- helpers -----------------------------------------------------------

    def _entries(self) -> dict[str, dict]:
        return load_entries(self._catalog)

    def _entry(self, slug: str) -> dict:
        entry = self._entries().get(slug)
        if entry is None:
            raise NxpmError("not-found", "That application is not in the vendor catalogue.")
        return entry

    def _record(self, slug: str) -> dict | None:
        record = load_catalog().get("apps", {}).get(_key(slug))
        if isinstance(record, dict) and record.get("origin") == "vendor":
            return record
        return None

    def _cached(self, entry: dict) -> aptrepo.Candidate | None:
        cached = self._latest.get(entry["id"])
        return cached[1] if cached is not None else None

    def _candidate(self, entry: dict, quiet: bool) -> aptrepo.Candidate | None:
        cached = self._latest.get(entry["id"])
        if cached is not None and self._clock() - cached[0] < CACHE_SECONDS:
            return cached[1]
        try:
            candidate = aptrepo.newest(entry["repository"], entry["package"], self._opener or _opener())
        except NxpmError:
            if quiet:
                return cached[1] if cached is not None else None
            raise
        self._latest[entry["id"]] = (self._clock(), candidate)
        return candidate

    def _package(self, entry: dict, latest: aptrepo.Candidate | None) -> Package:
        record = self._record(entry["id"])
        version = str(record.get("version") or "") if record else ""
        available = latest.version if latest else ""
        return Package(
            id=f"vendor:{entry['id']}",
            name=entry["name"],
            source="vendor",
            summary=entry["summary"],
            version=version,
            available_version=available,
            kind="tool" if entry["command"] else "app",
            installed=record is not None,
            update=bool(record and available and aptrepo.compare_versions(available, version) > 0),
            icon_name=entry["id"],
            size=latest.size if latest else 0,
            risk="medium",
            preferred=True,
        )


def command_path(command: str) -> Path:
    return Path.home() / ".local" / "bin" / command


def _marker(slug: str) -> str:
    return f"# Written by NXPM for {_key(slug)}. Removed with the application."


def _is_ours(path: Path, slug: str) -> bool:
    if path.is_symlink() or not path.is_file():
        return False
    try:
        return _marker(slug) in path.read_text(encoding="utf-8").splitlines()
    except (OSError, UnicodeError):
        return False


def _refuse_taken(entry: dict) -> None:
    path = command_path(entry["command"])
    if (path.exists() or path.is_symlink()) and not _is_ours(path, entry["id"]):
        raise NxpmError(
            "failed",
            f"There is already a «{entry['command']}» in ~/.local/bin that NXPM did not put there. It was left alone.",
        )


def _write_command(entry: dict, current: Path, program: str) -> Path:
    """A launcher in ~/.local/bin, through ``current`` so it survives updates."""

    _refuse_taken(entry)
    path = command_path(entry["command"])
    path.parent.mkdir(parents=True, exist_ok=True)
    lines = ["#!/bin/sh", _marker(entry["id"])]
    lines += [f"export {name}={shlex.quote(value)}" for name, value in entry["env"].items()]
    lines.append(f'exec {shlex.quote(str(current / program))} "$@"')
    temporary = path.with_name(f".{entry['command']}.nxpm")
    temporary.write_text("\n".join(lines) + "\n", encoding="utf-8")
    temporary.chmod(0o755)
    temporary.replace(path)
    return path


def _key(slug: str) -> str:
    return f"vendor-{slug}"


def _slug(package_id: str) -> str:
    source, payload = parse_package_id(package_id)
    if source != "vendor":
        raise NxpmError("invalid-input", "That identifier is not a vendor application.")
    return payload


def _folder_name(version: str) -> str:
    return "v-" + re.sub(r"[^A-Za-z0-9._+~-]+", "-", version)[:100]


def _previous(record: dict | None) -> str:
    return _folder_name(str(record.get("version") or "")) if record else ""


def _point(link: Path, target: str) -> None:
    """Move ``current`` to a new version in one step."""

    temporary = link.with_name("current.new")
    temporary.unlink(missing_ok=True)
    temporary.symlink_to(target)
    temporary.replace(link)


def _desktop_fields(path: Path) -> dict[str, str]:
    fields: dict[str, str] = {}
    section = ""
    for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
        if line.startswith("["):
            section = line.strip()
            continue
        key, separator, value = line.partition("=")
        if separator and section == "[Desktop Entry]":
            fields[key.strip()] = value.strip()
    return fields


def _vendor_entries(root: Path) -> list[tuple[str, dict[str, str]]]:
    """The menu entries the vendor ships, as ``(name without .desktop, fields)``."""

    directory = root / "usr" / "share" / "applications"
    files = sorted(directory.glob("*.desktop")) if directory.is_dir() else []
    return [(f.stem, _desktop_fields(f)) for f in files if f.resolve().is_relative_to(root.resolve())]


def _vendor_entry(root: Path, package: str) -> dict[str, str]:
    """The fields of the program's own menu entry, not of a hidden helper."""

    entries = _vendor_entries(root)
    named = [fields for stem, fields in entries if stem == package]
    visible = [fields for _stem, fields in entries if fields.get("NoDisplay", "").lower() != "true"]
    chosen = named or visible or [fields for _stem, fields in entries]
    return chosen[0] if chosen else {}


def _find_program(root: Path, entry: dict) -> str:
    """The program to start, relative to the unpacked package."""

    inside = root.resolve()

    def usable(relative: str) -> bool:
        path = root / relative
        return path.is_file() and path.resolve().is_relative_to(inside)

    package = entry["package"]
    if entry["program"]:
        candidates = [entry["program"]]
    else:
        command = _vendor_entry(root, package).get("Exec", "").split()
        named = command[0].strip("\"'").lstrip("/") if command else ""
        candidates = [f"usr/lib/{package}/{package}", f"opt/{package}/{package}"]
        if _PROGRAM.match(named) and ".." not in named.split("/"):
            candidates.append(named)
        candidates.append(f"usr/bin/{package}")
    for relative in candidates:
        if usable(relative):
            (root / relative).resolve().chmod(0o755)
            return relative
    raise NxpmError("unsupported", "The vendor's package does not contain a program NXPM can start.")


def _icon(root: Path, name: str) -> str:
    """The largest PNG (or the SVG) the package ships under ``name``."""

    if not re.match(r"^[A-Za-z0-9._+-]+$", name or ""):
        return "application-x-executable"
    inside = root.resolve()
    best = ""
    size = -1
    themes = root / "usr" / "share" / "icons" / "hicolor"
    for found in themes.glob(f"*/apps/{name}.*") if themes.is_dir() else []:
        folder = found.parent.parent.name
        rank = 10_000 if found.suffix == ".svg" else int(folder.split("x")[0]) if folder[0].isdigit() else 0
        if found.suffix in {".png", ".svg"} and rank > size and found.resolve().is_relative_to(inside):
            best, size = str(found), rank
    pixmap = root / "usr" / "share" / "pixmaps" / f"{name}.png"
    if not best and pixmap.is_file() and pixmap.resolve().is_relative_to(inside):
        best = str(pixmap)
    return best or "application-x-executable"


def _write_entry(entry: dict, current: Path, program: str) -> Path:
    fields = _vendor_entry(current.parent / os.readlink(current), entry["package"])
    icon = _icon(current.parent / os.readlink(current), fields.get("Icon", entry["package"]))
    # Through ``current``, so the entry survives updates.
    icon = icon.replace(str(current.parent / os.readlink(current)), str(current))
    lines = ["[Desktop Entry]", "Type=Application", "Terminal=false", "StartupNotify=true"]
    fields.setdefault("Name", entry["name"])
    for key in _KEPT_KEYS:
        value = " ".join(fields.get(key, "").split())
        if key == "MimeType":
            # An assistant with a built-in browser must not offer to be the desktop's browser.
            value = "".join(f"{kind};" for kind in value.split(";") if kind and kind not in _BROWSER_TYPES)
        if value:
            lines.append(f"{key}={value}")
    lines.append(f"Exec={desktop_exec_escape(str(current / program))} %U")
    lines.append(f"Icon={icon}")
    lines.append("X-Nodalix-Package-Manager=nxpm")
    path = desktop_path(_key(entry["id"]))
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    _write_link_handler(entry, current, program, icon)
    _refresh_menu()
    return path


def _handler_path(slug: str) -> Path:
    return desktop_path(f"{_key(slug)}-links")


def _write_link_handler(entry: dict, current: Path, program: str, icon: str) -> None:
    """A vendor's hidden entry that opens its links with extra arguments, kept as it is."""

    handler = _handler_path(entry["id"])
    handler.unlink(missing_ok=True)
    for _stem, fields in _vendor_entries(current.parent / os.readlink(current)):
        command = fields.get("Exec", "").split()
        kinds = [k for k in fields.get("MimeType", "").split(";") if k and k not in _BROWSER_TYPES]
        arguments = command[1:]
        if fields.get("NoDisplay", "").lower() != "true" or not kinds or not command:
            continue
        if command[0].strip("\"'").lstrip("/") != program:
            continue
        if not all(re.match(r"^(--?[A-Za-z0-9=-]+|%[fFuU])$", word) for word in arguments):
            continue
        handler.write_text(
            "\n".join(
                [
                    "[Desktop Entry]",
                    "Type=Application",
                    "NoDisplay=true",
                    f"Name={' '.join(entry['name'].split())}",
                    f"MimeType={''.join(kind + ';' for kind in kinds)}",
                    f"Exec={' '.join([desktop_exec_escape(str(current / program)), *arguments])}",
                    f"Icon={icon}",
                    "X-Nodalix-Package-Manager=nxpm",
                ]
            )
            + "\n",
            encoding="utf-8",
        )
        return


def _refresh_menu() -> None:
    """Tell the desktop about new URL handlers, when the tool is there."""

    tool = shutil.which("update-desktop-database")
    if tool is None:
        return
    try:
        subprocess.run([tool, str(data_home() / "applications")], check=False, capture_output=True, timeout=30)
    except subprocess.TimeoutExpired:
        pass
