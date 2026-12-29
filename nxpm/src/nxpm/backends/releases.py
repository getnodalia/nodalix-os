"""Applications their makers publish as an AppImage or an archive on GitHub.

The catalogue (``release-apps.json``) names each application, the repository
that publishes it and the file of the release to take, with ``{version}``
where the file name carries the version. NXPM downloads that file into
``~/Applications``, gives it a menu entry with the application's own icon and
updates it when the repository publishes a new release. Nothing needs root and
nothing downloaded is run while installing.

The download stays on HTTPS and on the hosts GitHub serves release files from.
When the release page lists the file's SHA-256, the download has to match it.
"""

from __future__ import annotations

import fnmatch
import json
import os
import re
import shutil
import stat
import tarfile
import tempfile
import time
import urllib.request
import zipfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path, PurePosixPath

from nxpm import appicon
from nxpm.applications import (
    applications_dir,
    desktop_path,
    load_catalog,
    remove_tree,
    safe_key,
    update_catalog,
    write_desktop,
)
from nxpm.errors import NxpmError
from nxpm.github_releases import release_payload
from nxpm.model import Package, parse_package_id
from nxpm.updates_appimage import _https_asset, _opener, _stream_limited, look_like_appimage

SYSTEM_CATALOG = "/usr/share/nodalix/release-apps.json"
# The catalogue's own copy of each icon, for the apps that do not carry one.
SYSTEM_ICONS = "/usr/share/nodalix/app-icons"
GROUPS = ("ai", "work", "chat", "dev", "create", "games", "tools")
CACHE_SECONDS = 3600
_CATEGORIES = {
    "ai": "Utility;",
    "work": "Office;",
    "chat": "Network;",
    "dev": "Development;",
    "create": "Graphics;",
    "games": "Game;",
    "tools": "Utility;",
}
_SLUG = re.compile(r"^[a-z0-9][a-z0-9-]{0,40}$")
_REPO = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]*/[A-Za-z0-9][A-Za-z0-9._-]*$")
_ASSET = re.compile(r"^[A-Za-z0-9._+*{}-]{1,120}$")
_MEMBER = re.compile(r"^[A-Za-z0-9._+*{} -]+(/[A-Za-z0-9._+*{} -]+){0,7}$")
_VERSION = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._+-]{0,60}$")
_ARCHIVES = (".tar.gz", ".tar.xz", ".zip")
_MAX_UNPACKED = 8 * 1024 * 1024 * 1024
_MAX_MEMBERS = 100_000


def catalog_location() -> Path:
    override = os.environ.get("NXPM_RELEASE_CATALOG")
    if override:
        return Path(override)
    system = Path(SYSTEM_CATALOG)
    if system.is_file():
        return system
    # A checkout of nodalix-os: nxpm/src/nxpm/backends/releases.py -> nxpm/share/.
    return Path(__file__).resolve().parents[3] / "share" / "release-apps.json"


def icons_location() -> Path:
    system = Path(SYSTEM_ICONS)
    if system.is_dir():
        return system
    return catalog_location().parent / "app-icons"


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
        entry = {
            key: str(row.get(key) or "")
            for key in ("id", "name", "summary", "group", "repo", "asset", "binary", "icon", "tag_prefix")
        }
        entry["kind"] = str(row.get("kind") or "appimage")
        if not (_SLUG.match(entry["id"]) and _REPO.match(entry["repo"]) and _ASSET.match(entry["asset"])):
            continue
        if entry["group"] not in GROUPS:
            continue
        if entry["kind"] == "appimage":
            if not entry["asset"].endswith(".AppImage"):
                continue
        elif entry["kind"] == "archive":
            if not entry["asset"].endswith(_ARCHIVES) or not _safe_member(entry["binary"]):
                continue
            if entry["icon"] and not _safe_member(entry["icon"]):
                continue
        else:
            continue
        entry["name"] = entry["name"] or entry["id"]
        entries[entry["id"]] = entry
    return entries


def _safe_member(name: str) -> bool:
    return bool(_MEMBER.match(name)) and ".." not in PurePosixPath(name).parts


class ReleaseBackend:
    source = "release"

    def __init__(self, catalog: Path | None = None, opener=None, clock=time.monotonic) -> None:
        self._catalog = catalog
        self._opener = opener
        self._clock = clock
        self._latest_cache: dict[str, tuple[float, dict | None]] = {}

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
        """Every application of the catalogue, without asking the network."""

        return [self._package(entry, self._cached(entry)) for entry in self._entries().values()]

    def list_installed(self) -> list[Package]:
        return [package for package in self.list_catalog() if package.installed]

    def list_updates(self) -> list[Package]:
        installed = [entry for entry in self._entries().values() if self._record(entry["id"]) is not None]
        if not installed:
            return []
        with ThreadPoolExecutor(max_workers=min(len(installed), 8)) as pool:
            latest = list(pool.map(lambda entry: self._fetch_latest(entry, quiet=True), installed))
        packages = [self._package(entry, found) for entry, found in zip(installed, latest)]
        return [package for package in packages if package.update]

    def details(self, package_id: str) -> Package:
        entry = self._entry(_slug(package_id))
        return self._package(entry, self._fetch_latest(entry, quiet=True))

    # -- changes -----------------------------------------------------------

    def apply(self, package_id: str, operation: str, progress) -> None:
        slug = _slug(package_id)
        entry = self._entry(slug)
        installed = self._record(slug) is not None
        if operation == "remove":
            self._remove(slug)
            progress(1.0, "Removed from Applications")
            return
        if operation not in {"install", "update"}:
            raise NxpmError("unsupported", "That operation is not available for this application.")
        if operation == "install" and installed:
            raise NxpmError("failed", "That application is already installed.")
        if operation == "update" and not installed:
            raise NxpmError("not-found", "That application is not installed.")
        self._install(entry, operation, progress)

    def _install(self, entry: dict, operation: str, progress) -> None:
        slug = entry["id"]
        progress(0.05, "Looking up the latest release")
        latest = self._fetch_latest(entry, quiet=False)
        if latest is None:
            raise NxpmError("failed", "The latest release does not carry the file for this application.")
        record = self._record(slug)
        if operation == "update" and record is not None and record.get("version") == latest["version"]:
            progress(1.0, "Already up to date")
            return
        key = _key(slug)
        root = applications_dir()
        download = root / f"{key}.partial"
        download.unlink(missing_ok=True)
        try:
            progress(0.1, f"Downloading {entry['name']} {latest['version']}")
            digest = _download(latest["url"], download, self._opener or _opener())
            if latest["digest"] and latest["digest"] != digest:
                raise NxpmError("failed", "The downloaded file does not match its published SHA-256.")
            with tempfile.TemporaryDirectory(prefix="nxpm-") as temporary:
                if entry["kind"] == "appimage":
                    executable, icon, extra = self._place_appimage(key, download, Path(temporary))
                else:
                    progress(0.85, "Unpacking")
                    executable, icon, extra = self._place_archive(entry, key, download, latest["version"])
                progress(0.95, "Adding it to the menu")
                self._write_menu(entry, key, executable, icon, extra)
        finally:
            download.unlink(missing_ok=True)
        data = {
            "name": entry["name"],
            "format": entry["kind"],
            "file": f"{key}.AppImage" if entry["kind"] == "appimage" else f"{key}.app",
            "update_info": "",
            "summary": entry["summary"],
            "origin": "release",
            "slug": slug,
            "version": latest["version"],
        }
        update_catalog(lambda catalog: catalog["apps"].__setitem__(key, data))
        progress(1.0, "Installed" if operation == "install" else "Updated")

    def _place_appimage(self, key: str, download: Path, workdir: Path):
        if not look_like_appimage(download):
            raise NxpmError("failed", "The published file is not an AppImage NXPM can install.")
        embedded = appicon.read_appimage(download, workdir)
        icon = appicon.install_icon(embedded.icon, f"nxpm-{key}") if embedded.icon else ""
        destination = applications_dir() / f"{key}.AppImage"
        download.chmod(0o755)
        download.replace(destination)
        return destination, icon, embedded

    def _place_archive(self, entry: dict, key: str, download: Path, version: str):
        root = applications_dir()
        staging = root / f"{key}.new"
        folder = root / f"{key}.app"
        if staging.exists():
            remove_tree(staging, root)
        try:
            unpack(download, entry["asset"], staging)
            binary = _member(staging, entry["binary"], version)
            if binary is None:
                raise NxpmError("failed", "The archive does not contain the program it should.")
            binary.chmod(binary.stat().st_mode | 0o755)
            relative = binary.relative_to(staging.resolve())
            icon = ""
            picture = _member(staging, entry["icon"], version) if entry["icon"] else None
            if picture is not None:
                icon = appicon.install_icon(picture, f"nxpm-{key}")
            if folder.exists():
                remove_tree(folder, root)
            staging.rename(folder)
        finally:
            if staging.exists():
                remove_tree(staging, root)
        return folder / relative, icon, appicon.Embedded()

    def _write_menu(self, entry: dict, key: str, executable: Path, icon: str, extra) -> None:
        if not icon:
            bundled = icons_location() / f"{entry['id']}.png"
            if bundled.is_file():
                icon = appicon.install_icon(bundled, f"nxpm-{key}")
        menu = write_desktop(key, entry["name"], executable, entry["summary"], icon)
        lines = []
        for line in menu.read_text(encoding="utf-8").splitlines():
            if line.startswith("Categories="):
                line = f"Categories={_CATEGORIES[entry['group']]}"
            elif line.startswith("Exec=") and extra.schemes:
                line += " %U"
            lines.append(line)
        wmclass = " ".join(extra.wmclass.split())
        if wmclass:
            lines.append(f"StartupWMClass={wmclass}")
        if extra.schemes:
            lines.append("MimeType=" + "".join(f"x-scheme-handler/{scheme};" for scheme in extra.schemes))
        menu.write_text("\n".join(lines) + "\n", encoding="utf-8")

    def _remove(self, slug: str) -> None:
        record = self._record(slug)
        if record is None:
            raise NxpmError("not-found", "That application is not installed.")
        key = _key(slug)
        root = applications_dir()
        for name in (f"{key}.AppImage", f"{key}.app", f"{key}.partial", f"{key}.new"):
            path = root / name
            if path.exists() or path.is_symlink():
                remove_tree(path, root)
        desktop_path(key).unlink(missing_ok=True)
        appicon.remove_icon(f"nxpm-{key}")
        update_catalog(lambda catalog: catalog["apps"].pop(key, None))

    # -- helpers -----------------------------------------------------------

    def _entries(self) -> dict[str, dict]:
        return load_entries(self._catalog)

    def _entry(self, slug: str) -> dict:
        entry = self._entries().get(slug)
        if entry is None:
            raise NxpmError("not-found", "That application is not in the catalogue.")
        return entry

    def _record(self, slug: str) -> dict | None:
        record = load_catalog().get("apps", {}).get(_key(slug))
        if isinstance(record, dict) and record.get("origin") == "release":
            return record
        return None

    def _cached(self, entry: dict) -> dict | None:
        cached = self._latest_cache.get(entry["id"])
        return cached[1] if cached is not None else None

    def _fetch_latest(self, entry: dict, quiet: bool) -> dict | None:
        cached = self._latest_cache.get(entry["id"])
        if cached is not None and self._clock() - cached[0] < CACHE_SECONDS:
            return cached[1]
        try:
            latest = latest_release(entry, self._opener or _opener())
        except NxpmError:
            if quiet:
                # Offline or rate limited: keep what is known, ask again later.
                return cached[1] if cached is not None else None
            raise
        self._latest_cache[entry["id"]] = (self._clock(), latest)
        return latest

    def _package(self, entry: dict, latest: dict | None) -> Package:
        record = self._record(entry["id"])
        installed = record is not None
        version = str(record.get("version") or "") if record else ""
        available = latest["version"] if latest else ""
        return Package(
            id=f"release:{entry['id']}",
            name=entry["name"],
            source="release",
            summary=entry["summary"],
            version=version,
            available_version=available,
            kind="app",
            installed=installed,
            update=bool(installed and available and available != version),
            icon_name=f"nxpm-{_key(entry['id'])}" if installed else "",
            size=int(latest["size"]) if latest else 0,
            risk="low",
        )


def _key(slug: str) -> str:
    """The name in ~/Applications; the prefix keeps it apart from imported and Nodalia apps."""

    return safe_key(f"release-{slug}")


def _slug(package_id: str) -> str:
    source, payload = parse_package_id(package_id)
    if source != "release":
        raise NxpmError("invalid-input", "That identifier is not an application from a release.")
    return payload


def latest_release(entry: dict, opener) -> dict | None:
    """The newest release's version and the file of the catalogue entry in it."""

    payload = release_payload(entry["repo"], "latest", opener)
    tag = str(payload.get("tag_name") or "")
    prefix = entry.get("tag_prefix") or ""
    if prefix:
        version = tag[len(prefix) :] if tag.startswith(prefix) else ""
    else:
        version = tag[1:] if re.match(r"^v\d", tag) else tag
    if not _VERSION.match(version):
        return None
    pattern = entry["asset"].replace("{version}", version)
    for asset in payload.get("assets") or []:
        if not isinstance(asset, dict):
            continue
        name = str(asset.get("name") or "")
        link = str(asset.get("browser_download_url") or "")
        if fnmatch.fnmatchcase(name, pattern) and _https_asset(link):
            digest = str(asset.get("digest") or "")
            return {
                "version": version,
                "name": name,
                "url": link,
                "size": int(asset.get("size") or 0),
                "digest": digest.removeprefix("sha256:") if digest.startswith("sha256:") else "",
            }
    return None


def _download(url: str, destination: Path, opener) -> str:
    request = urllib.request.Request(url, headers={"User-Agent": "NXPM/0.1"})
    try:
        with opener.open(request, timeout=60) as response:
            return _stream_limited(response, destination)
    except OSError as exc:
        raise NxpmError("failed", "The application could not be downloaded.") from exc


def unpack(archive: Path, name: str, destination: Path) -> None:
    """Unpack a release archive into a new folder, refusing anything that would leave it."""

    destination.mkdir(parents=True)
    try:
        if name.endswith(".zip"):
            _unpack_zip(archive, destination)
        else:
            _unpack_tar(archive, destination)
    except (OSError, EOFError, tarfile.TarError, zipfile.BadZipFile, ValueError) as exc:
        raise NxpmError("failed", "The downloaded archive could not be unpacked safely.") from exc


def _unpack_tar(archive: Path, destination: Path) -> None:
    with tarfile.open(archive) as handle:
        members = handle.getmembers()
        if len(members) > _MAX_MEMBERS or sum(member.size for member in members) > _MAX_UNPACKED:
            raise ValueError("archive too large")
        # "data" refuses absolute paths, "..", links that leave the folder and device files.
        handle.extractall(destination, members=members, filter="data")


def _unpack_zip(archive: Path, destination: Path) -> None:
    with zipfile.ZipFile(archive) as handle:
        members = handle.infolist()
        if len(members) > _MAX_MEMBERS or sum(member.file_size for member in members) > _MAX_UNPACKED:
            raise ValueError("archive too large")
        for member in members:
            path = PurePosixPath(member.filename)
            mode = member.external_attr >> 16
            if path.is_absolute() or ".." in path.parts or "\\" in member.filename or stat.S_ISLNK(mode):
                raise ValueError("unsafe member")
            target = destination.joinpath(*path.parts)
            if member.is_dir():
                target.mkdir(parents=True, exist_ok=True)
                continue
            target.parent.mkdir(parents=True, exist_ok=True)
            with handle.open(member) as source, target.open("wb") as output:
                shutil.copyfileobj(source, output)
            target.chmod(0o755 if mode & 0o111 else 0o644)


def _member(root: Path, pattern: str, version: str) -> Path | None:
    """The one file of the unpacked archive the catalogue names."""

    inside = root.resolve()
    for found in sorted(inside.glob(pattern.replace("{version}", version))):
        if found.is_file() and found.resolve().is_relative_to(inside):
            return found.resolve()
    return None
