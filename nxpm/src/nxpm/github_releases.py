"""A release's files from GitHub's web pages, which have no hourly request limit.

GitHub's REST API answers 60 anonymous requests an hour per IP address, and a household with a few
Nodalia machines spends that without trying. The pages a browser reads to show a release are not
the API and are not counted against it, so the lookup reads them first and only falls back to the
API when they cannot be read:

- ``github.com/<repo>/releases/latest`` redirects to the newest release's tag;
- ``github.com/<repo>/releases/expanded_assets/<tag>`` lists that release's files with their
  SHA-256 digests (what the release page loads when it opens the list of files).

The result is written in the shape of the API's release, so the callers read one format whichever
way it was found.
"""

from __future__ import annotations

import json
import re
from urllib.parse import unquote, urlparse

from nxpm.errors import NxpmError

_SITE = "https://github.com"
_API = "https://api.github.com"
_REPO = re.compile(r"^[A-Za-z0-9._-]+/[A-Za-z0-9._-]+$")
_TAG = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._+-]{0,127}$")
_SHA256 = re.compile(r"sha256:([0-9a-fA-F]{64})")
# A page of files is a few kilobytes; a hundred times that is not one.
_PAGE_LIMIT = 2 * 1024 * 1024
_MAX_ASSETS = 200
_NO_RELEASE = "There is no published release to download yet."


class _NothingListed(Exception):
    """GitHub's page for the latest release showed that there is none."""


def release_payload(repo: str, release: str, opener, *, assets: bool = True) -> dict:
    """The release ``release`` (``"latest"`` or a tag) of ``repo`` as the API writes it.

    ``tag_name`` and ``assets`` (each with ``name``, ``browser_download_url`` and, when the page shows
    one, ``digest``) are what the callers read. With ``assets=False`` only the tag is looked up.
    """

    if not _REPO.match(repo):
        raise NxpmError("invalid-input", "That GitHub repository name is not valid.")
    nothing_listed = False
    try:
        found = _from_pages(repo, release, opener, assets)
    except _NothingListed:
        found, nothing_listed = None, True
    except (OSError, ValueError, AttributeError, UnicodeError):
        found = None
    if found is not None:
        return found
    try:
        return _from_api(repo, release, opener)
    except NxpmError as exc:
        # The API has a limit per hour: when it cannot answer, the page already did.
        if nothing_listed:
            raise NxpmError("not-found", _NO_RELEASE) from exc
        raise


def _tag_of(repo: str, url: str) -> str | None:
    """The tag in ``https://github.com/<repo>/releases/tag/<tag>``, or None for any other page."""

    parsed = urlparse(url)
    if parsed.scheme != "https" or parsed.hostname != "github.com":
        return None
    prefix = f"/{repo}/releases/tag/"
    if not parsed.path.lower().startswith(prefix.lower()):
        return None
    tag = unquote(parsed.path[len(prefix) :])
    return tag if _TAG.match(tag) else None


def _from_pages(repo: str, release: str, opener, assets: bool) -> dict | None:
    import urllib.request

    if release == "latest":
        request = urllib.request.Request(f"{_SITE}/{repo}/releases/latest", headers={"User-Agent": "NXPM/0.1"})
        with opener.open(request, timeout=30) as response:
            landed = str(response.geturl())
        # With nothing published, "latest" leads back to the empty list of releases.
        if urlparse(landed).path.rstrip("/").lower() == f"/{repo}/releases".lower():
            raise _NothingListed
        tag = _tag_of(repo, landed)
        if tag is None:
            return None
    elif _TAG.match(release):
        tag = release
    else:
        return None
    if not assets:
        return {"tag_name": tag, "assets": []}
    request = urllib.request.Request(
        f"{_SITE}/{repo}/releases/expanded_assets/{tag}", headers={"User-Agent": "NXPM/0.1"}
    )
    with opener.open(request, timeout=30) as response:
        body = response.read(_PAGE_LIMIT + 1)
    if not isinstance(body, bytes) or len(body) > _PAGE_LIMIT:
        return None
    html = body.decode("utf-8", errors="replace")
    # A page that lists neither packages nor the source archives is not the page this reads
    # (GitHub changed it, or sent a sign-in or error page): let the API answer.
    if "/releases/download/" not in html and "/archive/refs/tags/" not in html:
        return None
    return {"tag_name": tag, "assets": parse_assets(html, repo, tag)}


def parse_assets(html: str, repo: str, tag: str) -> list[dict]:
    """The files and digests in the page ``releases/expanded_assets/<tag>`` answers."""

    needle = f'href="/{repo}/releases/download/{tag}/'
    starts = []
    at = html.find(needle)
    while at != -1:
        starts.append(at)
        at = html.find(needle, at + len(needle))
    files: list[dict] = []
    for index, start in enumerate(starts):
        # Everything up to the next file's link is this file's row: its digest is in it.
        end = starts[index + 1] if index + 1 < len(starts) else len(html)
        row = html[start + len(needle) : end]
        path = row.split('"', 1)[0]
        name = unquote(path)
        plain = (
            name
            and len(name) <= 255
            and not any(ch in name for ch in '/\\&<>"?#')
            and not any(ord(ch) < 32 or ord(ch) == 127 for ch in name)
            and all(33 <= ord(ch) < 127 for ch in path)
        )
        if not plain or any(entry["name"] == name for entry in files):
            continue
        entry = {"name": name, "browser_download_url": f"{_SITE}/{repo}/releases/download/{tag}/{path}"}
        digest = _SHA256.search(row)
        if digest:
            entry["digest"] = "sha256:" + digest.group(1).lower()
        files.append(entry)
        if len(files) >= _MAX_ASSETS:
            break
    return files


def _from_api(repo: str, release: str, opener) -> dict:
    import urllib.request

    endpoint = "releases/latest" if release == "latest" else f"releases/tags/{release}"
    request = urllib.request.Request(
        f"{_API}/repos/{repo}/{endpoint}",
        headers={"Accept": "application/vnd.github+json", "User-Agent": "NXPM/0.1"},
    )
    try:
        with opener.open(request, timeout=30) as response:
            payload = json.loads(response.read().decode("utf-8"))
    except (OSError, json.JSONDecodeError, UnicodeError) as exc:
        if getattr(exc, "code", None) == 404:
            raise NxpmError("not-found", _NO_RELEASE) from exc
        raise NxpmError("failed", "The GitHub release could not be read.") from exc
    if not isinstance(payload, dict):
        raise NxpmError("failed", "GitHub answered with something NXPM does not understand.")
    return payload
