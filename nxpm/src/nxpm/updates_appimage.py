"""Apply an AppImage update when the file itself names a verifiable channel.

GitHub release channels can be downloaded over HTTPS and checked for the ELF
header and AppImage Type-2 marker before the old file is replaced. Plain zsync
channels are reported and left untouched: NXPM does not guess how to
reconstruct them.
"""

from __future__ import annotations

import hashlib
import re
import urllib.request
from pathlib import Path
from urllib.parse import urlparse

from nxpm.errors import NxpmError
from nxpm.github_releases import release_payload

_GITHUB = re.compile(
    r"^gh-releases-zsync\|([A-Za-z0-9._-]+)\|([A-Za-z0-9._-]+)\|([A-Za-z0-9._-]+)\|([A-Za-z0-9._*+-]+)$"
)
_ALLOWED_HOSTS = {
    "github.com",
    "release-assets.githubusercontent.com",
    "objects.githubusercontent.com",
    "github-releases.githubusercontent.com",
}
_MAX_DOWNLOAD = 8 * 1024 * 1024 * 1024
_APPIMAGE_TYPE2 = b"AI\x02"


def describe_channel(information: str) -> str:
    text = (information or "").strip()
    if _GITHUB.match(text):
        return "github"
    if text.startswith("zsync|https://"):
        return "zsync"
    return ""


def look_like_appimage(path: Path) -> bool:
    try:
        with path.open("rb") as handle:
            header = handle.read(8)
            if not header.startswith(b"\x7fELF"):
                return False
            handle.seek(8)
            marker = handle.read(3)
            return marker == _APPIMAGE_TYPE2
    except OSError:
        return False


def published_digest(information: str, opener=None) -> str:
    """The SHA-256 GitHub shows for the file the update channel points at, or ""."""

    match = _GITHUB.match((information or "").strip())
    if match is None:
        return ""
    owner, repo, release, pattern = match.groups()
    try:
        payload = release_payload(f"{owner}/{repo}", release, opener or _opener())
    except (NxpmError, OSError):
        return ""
    digests = [
        str(asset.get("digest") or "").removeprefix("sha256:")
        for asset in payload.get("assets") or []
        if isinstance(asset, dict) and _name_matches(pattern, str(asset.get("name") or ""))
    ]
    return digests[0] if len(digests) == 1 else ""


def installed_digest(path: Path) -> str:
    try:
        return _sha256(path)
    except OSError:
        return ""


def apply_update(path: Path, information: str, opener=None) -> str:
    channel = describe_channel(information)
    if channel == "zsync":
        raise NxpmError(
            "unsupported",
            "This AppImage uses zsync. NXPM will not replace it without a verified updater.",
        )
    if channel != "github":
        raise NxpmError("unsupported", "This AppImage does not publish an update channel NXPM can verify.")
    owner, repo, release, pattern = _GITHUB.match(information.strip()).groups()
    temporary = path.with_name(path.name + ".partial")
    temporary.unlink(missing_ok=True)
    try:
        digest = _download_release_asset(owner, repo, release, pattern, temporary, opener or _opener())
        if not look_like_appimage(temporary):
            raise NxpmError("failed", "The published file is not an AppImage NXPM can install.")
        current = _sha256(path)
        if digest == current:
            temporary.unlink(missing_ok=True)
            return "The published AppImage matches the installed file."
        temporary.chmod(0o755)
        temporary.replace(path)
        path.chmod(0o755)
        return "The AppImage was replaced with the file published on GitHub."
    except Exception:
        temporary.unlink(missing_ok=True)
        raise


def _release_endpoint(release: str) -> str:
    if release == "latest":
        return "releases/latest"
    if release in {"latest-pre", "latest-all"}:
        raise NxpmError("unsupported", "NXPM only follows the latest stable release or a fixed tag.")
    return f"releases/tags/{release}"


def _download_release_asset(owner: str, repo: str, release: str, pattern: str, destination: Path, opener) -> str:
    _release_endpoint(release)  # refuses channels NXPM does not follow
    payload = release_payload(f"{owner}/{repo}", release, opener)
    matches = []
    for asset in payload.get("assets") or []:
        if not isinstance(asset, dict):
            continue
        name = str(asset.get("name") or "")
        link = str(asset.get("browser_download_url") or "")
        if _name_matches(pattern, name) and _https_asset(link):
            matches.append(link)
    if len(matches) != 1:
        raise NxpmError("failed", "The release does not contain one matching AppImage.")
    download = urllib.request.Request(matches[0], headers={"User-Agent": "NXPM/0.1"})
    try:
        with opener.open(download, timeout=60) as response:
            return _stream_limited(response, destination)
    except OSError as exc:
        raise NxpmError("failed", "The published AppImage could not be downloaded.") from exc


def _stream_limited(response, destination: Path, report=None) -> str:
    """Copy a download to ``destination``. ``report(done, total)`` follows it; total 0 if unknown."""

    digest = hashlib.sha256()
    total = 0
    declared = response.headers.get("Content-Length")
    declared_size = None
    if declared is not None:
        try:
            declared_size = int(declared)
        except ValueError:
            declared_size = None
        if declared_size is not None and declared_size > _MAX_DOWNLOAD:
            raise NxpmError("failed", "The published AppImage is larger than NXPM will download.")
    with destination.open("wb") as handle:
        while True:
            block = response.read(1024 * 1024)
            if not block:
                break
            total += len(block)
            if total > _MAX_DOWNLOAD:
                raise NxpmError("failed", "The published AppImage is larger than NXPM will download.")
            handle.write(block)
            digest.update(block)
            if report is not None:
                report(total, declared_size or 0)
        handle.flush()
    return digest.hexdigest()


def _sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def _name_matches(pattern: str, name: str) -> bool:
    import fnmatch

    if not name.endswith(".AppImage"):
        return False
    candidate = pattern[: -len(".zsync")] if pattern.endswith(".zsync") else pattern
    return fnmatch.fnmatch(name, candidate)


def _https_asset(url: str) -> bool:
    parsed = urlparse(url)
    return parsed.scheme == "https" and parsed.hostname in _ALLOWED_HOSTS


def _opener():
    class Redirect(urllib.request.HTTPRedirectHandler):
        def redirect_request(self, req, fp, code, msg, headers, newurl):
            if not str(newurl).startswith("https://"):
                raise NxpmError("failed", "The download left HTTPS.")
            return super().redirect_request(req, fp, code, msg, headers, newurl)

    return urllib.request.build_opener(Redirect)
