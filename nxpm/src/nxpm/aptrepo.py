"""Read a vendor's signed apt repository and unpack one of its packages.

Some programs that are not on Flathub are published by their own makers as
Debian packages in a signed apt repository. NXPM reads that repository the way
apt does, without installing anything into the system: ``Release`` must carry a
valid signature of the pinned key, the package index must match the hash in
``Release``, and the package must match the hash in the index.
Nothing is executed and no maintainer script is run.
"""

from __future__ import annotations

import datetime
import email.utils
import gzip
import hashlib
import io
import lzma
import os
import shutil
import subprocess
import tarfile
import tempfile
from dataclasses import dataclass
from pathlib import Path
from urllib.parse import urlparse

from nxpm.errors import NxpmError

_MAX_KEY = 256 * 1024
_MAX_RELEASE = 2 * 1024 * 1024
_MAX_INDEX = 32 * 1024 * 1024
_MAX_PACKAGE = 2 * 1024 * 1024 * 1024


@dataclass(frozen=True)
class Repository:
    """One vendor repository: where it is and which key signs it."""

    url: str
    key_url: str
    fingerprint: str
    suite: str = "stable"
    component: str = "main"
    architecture: str = "amd64"


@dataclass(frozen=True)
class Candidate:
    """The newest version of one package the signed index offers."""

    version: str
    url: str
    sha256: str
    size: int


def fetch(url: str, limit: int, opener) -> bytes:
    """The whole answer at ``url`` over HTTPS, refusing anything larger than ``limit``."""

    import urllib.request

    if urlparse(url).scheme != "https":
        raise NxpmError("invalid-input", "Vendor repositories are only read over HTTPS.")
    request = urllib.request.Request(url, headers={"User-Agent": "NXPM/0.1"})
    try:
        with opener.open(request, timeout=30) as response:
            body = response.read(limit + 1)
    except OSError as exc:
        raise NxpmError("failed", "The vendor's repository could not be reached.") from exc
    if len(body) > limit:
        raise NxpmError("failed", "The vendor's repository answered with a file that is too large.")
    return body


def verify_release(repository: Repository, opener) -> str:
    """The text of ``Release``, checked against ``Release.gpg`` and the pinned key.

    The detached pair is read rather than ``InRelease``: some vendors (Anthropic) build the
    latter so that apt accepts it and ``gpg`` calls its signature bad.
    """

    gpg = shutil.which("gpg")
    if gpg is None:
        raise NxpmError("unsupported", "GnuPG is needed to check the vendor's signature.")
    key = fetch(repository.key_url, _MAX_KEY, opener)
    directory = f"{repository.url}/dists/{repository.suite}"
    body = fetch(f"{directory}/Release", _MAX_RELEASE, opener)
    signature = fetch(f"{directory}/Release.gpg", _MAX_KEY, opener)
    with tempfile.TemporaryDirectory(prefix="nxpm-gpg-") as home:
        base = [gpg, "--homedir", home, "--batch", "--no-tty", "--no-autostart"]
        try:
            imported = subprocess.run(
                [*base, "--import"], input=key, capture_output=True, check=False, timeout=30
            )
            if imported.returncode != 0:
                raise NxpmError("failed", "The vendor's signing key could not be read.")
            release = Path(home) / "Release"
            release.write_bytes(body)
            detached = Path(home) / "Release.gpg"
            detached.write_bytes(signature)
            verified = subprocess.run(
                [*base, "--status-fd", "1", "--verify", str(detached), str(release)],
                capture_output=True,
                check=False,
                timeout=30,
            )
        except subprocess.TimeoutExpired as exc:
            raise NxpmError("failed", "Checking the vendor's signature took too long.") from exc
        if verified.returncode != 0 or not _signed_by(verified.stdout, repository.fingerprint):
            raise NxpmError("failed", "The vendor's repository is not signed with the expected key.")
    try:
        text = body.decode("utf-8")
    except UnicodeError as exc:
        raise NxpmError("failed", "The signed release file could not be read.") from exc
    _refuse_expired(text)
    return text


def _refuse_expired(release: str) -> None:
    """A release past its ``Valid-Until`` may be an old one served on purpose."""

    for line in release.splitlines():
        name, separator, value = line.partition(":")
        if not (separator and name == "Valid-Until"):
            continue
        try:
            until = email.utils.parsedate_to_datetime(value.strip())
        except (TypeError, ValueError) as exc:
            raise NxpmError("failed", "The vendor's release file has an unreadable date.") from exc
        if until.tzinfo is None:
            until = until.replace(tzinfo=datetime.timezone.utc)
        if until < datetime.datetime.now(datetime.timezone.utc):
            raise NxpmError("failed", "The vendor's repository has not been renewed and may be stale.")


def _signed_by(status: bytes, fingerprint: str) -> bool:
    """True when a VALIDSIG line names ``fingerprint`` as the signing key or its primary key."""

    wanted = fingerprint.replace(" ", "").upper()
    for line in status.decode("utf-8", "replace").splitlines():
        fields = line.split()
        if len(fields) >= 3 and fields[0] == "[GNUPG:]" and fields[1] == "VALIDSIG":
            if wanted in {fields[2].upper(), fields[-1].upper()}:
                return True
    return False


def release_hashes(release: str) -> dict[str, tuple[str, int]]:
    """``path -> (sha256, size)`` from the SHA256 section of a release file."""

    found: dict[str, tuple[str, int]] = {}
    inside = False
    for line in release.splitlines():
        if not line.startswith(" "):
            inside = line.rstrip() == "SHA256:"
            continue
        if not inside:
            continue
        fields = line.split()
        if len(fields) == 3 and len(fields[0]) == 64 and fields[1].isdigit():
            found[fields[2]] = (fields[0].lower(), int(fields[1]))
    return found


def package_index(repository: Repository, opener) -> str:
    """The ``Packages`` index named by the signed release, checked against its hash."""

    hashes = release_hashes(verify_release(repository, opener))
    directory = f"{repository.component}/binary-{repository.architecture}"
    for name, unpack in (("Packages.xz", lzma.decompress), ("Packages.gz", gzip.decompress), ("Packages", bytes)):
        entry = hashes.get(f"{directory}/{name}")
        if entry is None:
            continue
        digest, size = entry
        if size > _MAX_INDEX:
            raise NxpmError("failed", "The vendor's package index is too large.")
        body = fetch(f"{repository.url}/dists/{repository.suite}/{directory}/{name}", size, opener)
        if hashlib.sha256(body).hexdigest() != digest:
            raise NxpmError("failed", "The vendor's package index does not match its signature.")
        try:
            return unpack(body).decode("utf-8", "replace")
        except (OSError, lzma.LZMAError, ValueError) as exc:
            raise NxpmError("failed", "The vendor's package index could not be unpacked.") from exc
    raise NxpmError("failed", "The vendor's repository has no index for this computer.")


def stanzas(index: str):
    """Each package of a ``Packages`` index as a field dictionary."""

    fields: dict[str, str] = {}
    for line in index.splitlines():
        if not line.strip():
            if fields:
                yield fields
                fields = {}
            continue
        if line.startswith((" ", "\t")):
            continue
        key, separator, value = line.partition(":")
        if separator:
            fields[key] = value.strip()
    if fields:
        yield fields


def newest(repository: Repository, package: str, opener) -> Candidate:
    """The newest version of ``package`` in the signed index."""

    best: Candidate | None = None
    for fields in stanzas(package_index(repository, opener)):
        if fields.get("Package") != package:
            continue
        version = fields.get("Version", "")
        filename = fields.get("Filename", "")
        digest = fields.get("SHA256", "").lower()
        size = fields.get("Size", "")
        if not (version and filename and len(digest) == 64 and size.isdigit()):
            continue
        if filename.startswith("/") or ".." in filename.split("/"):
            continue
        if best is None or compare_versions(version, best.version) > 0:
            best = Candidate(version, f"{repository.url}/{filename}", digest, int(size))
    if best is None:
        raise NxpmError("not-found", "The vendor's repository does not offer that program.")
    return best


def _order(char: str) -> int:
    if char == "~":
        return -1
    if char.isalpha():
        return ord(char)
    return ord(char) + 256


def _compare_part(left: str, right: str) -> int:
    i = j = 0
    while i < len(left) or j < len(right):
        while (i < len(left) and not left[i].isdigit()) or (j < len(right) and not right[j].isdigit()):
            a = _order(left[i]) if i < len(left) and not left[i].isdigit() else 0
            b = _order(right[j]) if j < len(right) and not right[j].isdigit() else 0
            if a != b:
                return -1 if a < b else 1
            i += 1
            j += 1
        start_i, start_j = i, j
        while i < len(left) and left[i].isdigit():
            i += 1
        while j < len(right) and right[j].isdigit():
            j += 1
        a, b = int(left[start_i:i] or "0"), int(right[start_j:j] or "0")
        if a != b:
            return -1 if a < b else 1
    return 0


def compare_versions(left: str, right: str) -> int:
    """Debian's version order: negative, zero or positive."""

    def split(version: str) -> tuple[int, str, str]:
        epoch, separator, rest = version.partition(":")
        if not separator or not epoch.isdigit():
            epoch, rest = "0", version
        upstream, separator, revision = rest.rpartition("-")
        if not separator:
            upstream, revision = rest, ""
        return int(epoch), upstream, revision

    a, b = split(left), split(right)
    if a[0] != b[0]:
        return -1 if a[0] < b[0] else 1
    return _compare_part(a[1], b[1]) or _compare_part(a[2], b[2])


def download(candidate: Candidate, destination: Path, opener, progress=None) -> None:
    """Fetch the package and check it against the hash of the signed index."""

    import urllib.request

    if candidate.size > _MAX_PACKAGE or urlparse(candidate.url).scheme != "https":
        raise NxpmError("failed", "The vendor's package cannot be downloaded.")
    request = urllib.request.Request(candidate.url, headers={"User-Agent": "NXPM/0.1"})
    digest = hashlib.sha256()
    received = 0
    try:
        with opener.open(request, timeout=60) as response, destination.open("wb") as output:
            while chunk := response.read(1024 * 1024):
                received += len(chunk)
                if received > candidate.size:
                    raise NxpmError("failed", "The downloaded package is larger than announced.")
                digest.update(chunk)
                output.write(chunk)
                if progress is not None:
                    progress(received / max(candidate.size, 1))
    except OSError as exc:
        raise NxpmError("failed", "The package could not be downloaded.") from exc
    if received != candidate.size or digest.hexdigest() != candidate.sha256:
        raise NxpmError("failed", "The downloaded package does not match its signed checksum.")


def _data_member(package: Path, workspace: Path) -> Path:
    """Copy ``data.tar.*`` out of the ``ar`` archive without reading it all into memory."""

    with package.open("rb") as handle:
        if handle.read(8) != b"!<arch>\n":
            raise NxpmError("failed", "The vendor's file is not a Debian package.")
        while header := handle.read(60):
            if len(header) < 60 or header[58:60] != b"`\n":
                break
            name = header[:16].decode("ascii", "replace").strip().rstrip("/")
            try:
                size = int(header[48:58].decode("ascii").strip())
            except ValueError as exc:
                raise NxpmError("failed", "The Debian archive header is not valid.") from exc
            if name in {"data.tar", "data.tar.gz", "data.tar.xz", "data.tar.zst", "data.tar.bz2"}:
                target = workspace / name
                remaining = size
                with target.open("wb") as output:
                    while remaining:
                        chunk = handle.read(min(remaining, 1024 * 1024))
                        if not chunk:
                            raise NxpmError("failed", "The Debian archive is truncated.")
                        output.write(chunk)
                        remaining -= len(chunk)
                return target
            handle.seek(size + size % 2, io.SEEK_CUR)
    raise NxpmError("failed", "The Debian package has no data archive.")


def _decompress_zstd(source: Path) -> Path:
    tool = shutil.which("zstd")
    if tool is None:
        raise NxpmError("unsupported", "zstd is needed to unpack this package.")
    target = source.with_suffix("")
    try:
        completed = subprocess.run(
            [tool, "-d", "-q", "-f", "-o", str(target), str(source)], capture_output=True, check=False, timeout=600
        )
    except subprocess.TimeoutExpired as exc:
        raise NxpmError("failed", "Unpacking the package took too long.") from exc
    if completed.returncode != 0:
        raise NxpmError("failed", "The package data could not be unpacked.")
    return target


def unpack(package: Path, destination: Path) -> None:
    """Unpack the program's files into ``destination``, keeping no setuid bits."""

    from nxpm.foreign import _neutralize

    destination.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory(prefix="nxpm-deb-", dir=destination.parent) as workspace:
        data = _data_member(package, Path(workspace))
        if data.name.endswith(".zst"):
            data = _decompress_zstd(data)
        try:
            with tarfile.open(data, mode="r:*") as archive:
                archive.extractall(destination, filter=_keep_inside)
        except (tarfile.TarError, OSError) as exc:
            raise NxpmError("failed", "The package data could not be unpacked.") from exc
    _neutralize(destination)


def _keep_inside(member: tarfile.TarInfo, destination: str):
    """The ``data`` filter, with absolute links inside the package made relative.

    Debian packages often link ``/usr/bin/name`` to ``/usr/lib/name/name``. Unpacked somewhere
    else, such a link would point at the system, so it is rewritten to point inside the package.
    """

    if member.issym() and member.linkname.startswith("/"):
        here = os.path.dirname(member.name.lstrip("./")) or "."
        member = member.replace(linkname=os.path.relpath(member.linkname.lstrip("/"), here), deep=False)
    return tarfile.data_filter(member, destination)
