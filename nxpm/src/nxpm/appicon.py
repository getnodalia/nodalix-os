"""The icon and menu details an application ships inside its own AppImage.

The file is never run: its squashfs image is opened with ``unsquashfs`` and
only the menu entry and the icon are taken out, into a temporary folder. A
link inside the image is followed only while it stays inside that folder.
"""

from __future__ import annotations

import os
import shutil
import struct
import subprocess
from dataclasses import dataclass, field
from pathlib import Path

from nxpm.applications import data_home

_MAX_ICON = 8 * 1024 * 1024
_MAX_ENTRY = 256 * 1024
_TIMEOUT = 180
_HOPS = 6
_SIZES = (512, 256, 128, 96, 64, 48, 32, 24, 22, 16)
_PNG = b"\x89PNG\r\n\x1a\n"
# Links the web browser answers; an application does not get to take them over.
_BROWSER_SCHEMES = {"http", "https", "ftp", "file", "mailto", "about", "unknown", "chrome"}


@dataclass
class Embedded:
    icon: Path | None = None
    wmclass: str = ""
    schemes: list[str] = field(default_factory=list)


def squashfs_offset(path: Path) -> int | None:
    """Where the filesystem starts in a Type-2 AppImage: right after its ELF runtime."""

    try:
        with path.open("rb") as handle:
            header = handle.read(64)
            if len(header) < 64 or not header.startswith(b"\x7fELF") or header[4] != 2 or header[5] != 1:
                return None
            table = struct.unpack_from("<Q", header, 40)[0]
            entry, count = struct.unpack_from("<HH", header, 58)
            offset = table + entry * count
            handle.seek(offset)
            return offset if handle.read(4) == b"hsqs" else None
    except (OSError, struct.error):
        return None


def _extract(image: Path, offset: int, destination: Path, patterns: list[str]) -> bool:
    tool = shutil.which("unsquashfs")
    if tool is None:
        return False
    try:
        # unsquashfs answers 2 when some file could not be written exactly as stored; what
        # matters here is whether the wanted files exist afterwards, so the code is not read.
        subprocess.run(
            [tool, "-o", str(offset), "-n", "-no-xattrs", "-f", "-d", str(destination), str(image), *patterns],
            check=False,
            capture_output=True,
            timeout=_TIMEOUT,
        )
    except (OSError, subprocess.TimeoutExpired):
        return False
    return destination.is_dir()


def _follow(image: Path, offset: int, root: Path, relative: str) -> Path | None:
    """The regular file at ``relative``, following links that stay inside the image."""

    for _hop in range(_HOPS):
        candidate = root / relative
        if not candidate.is_symlink() and not candidate.exists():
            _extract(image, offset, root, [relative])
        if candidate.is_symlink():
            target = os.readlink(candidate)
            if os.path.isabs(target):
                return None
            relative = os.path.normpath(os.path.join(os.path.dirname(relative), target))
            if relative == ".." or relative.startswith("../"):
                return None
            continue
        if not candidate.is_file() or not candidate.resolve().is_relative_to(root.resolve()):
            return None
        return candidate
    return None


def _desktop_values(path: Path) -> dict[str, str]:
    values: dict[str, str] = {}
    if path.stat().st_size > _MAX_ENTRY:
        return values
    section = ""
    for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
        line = line.strip()
        if line.startswith("["):
            section = line
        elif section == "[Desktop Entry]" and "=" in line:
            key, value = line.split("=", 1)
            values.setdefault(key.strip(), value.strip())
    return values


def png_size(path: Path) -> int:
    """The width of a PNG, or 0 when the file is not one."""

    try:
        with path.open("rb") as handle:
            header = handle.read(24)
    except OSError:
        return 0
    if len(header) < 24 or not header.startswith(_PNG):
        return 0
    return struct.unpack_from(">I", header, 16)[0]


def _is_svg(path: Path) -> bool:
    try:
        with path.open("rb") as handle:
            head = handle.read(4096)
    except OSError:
        return False
    return b"<svg" in head


def _best_icon(candidates: list[Path]) -> Path | None:
    """A vector icon if there is one, otherwise the largest PNG."""

    usable = [item for item in candidates if item.stat().st_size <= _MAX_ICON]
    for item in usable:
        if item.suffix == ".svg" and _is_svg(item):
            return item
    pictures = [(png_size(item), item) for item in usable]
    pictures = [pair for pair in pictures if pair[0] > 0]
    return max(pictures, key=lambda pair: pair[0])[1] if pictures else None


def read_appimage(image: Path, workdir: Path) -> Embedded:
    """What the AppImage says about its icon and windows. Empty when it cannot be read."""

    found = Embedded()
    offset = squashfs_offset(image)
    if offset is None:
        return found
    root = workdir / "image"
    if not _extract(image, offset, root, [".DirIcon", "*.desktop", "*.png", "*.svg"]):
        return found
    entries = sorted(root.glob("*.desktop"), key=lambda item: (len(item.name), item.name))
    values: dict[str, str] = {}
    for entry in entries:
        real = _follow(image, offset, root, entry.name)
        if real is not None:
            values = _desktop_values(real)
            break
    found.wmclass = values.get("StartupWMClass", "")
    for mime in values.get("MimeType", "").split(";"):
        scheme = mime.removeprefix("x-scheme-handler/")
        if (
            scheme != mime
            and scheme.replace("-", "").isalnum()
            and scheme not in _BROWSER_SCHEMES
            and scheme not in found.schemes
        ):
            found.schemes.append(scheme)

    name = values.get("Icon", "")
    candidates: list[Path] = []
    if name and "/" not in name and not name.startswith("."):
        themed = [
            f"{prefix}share/icons/hicolor/*/apps/{name}.{kind}"
            for prefix in ("usr/", "")
            for kind in ("png", "svg")
        ]
        _extract(image, offset, root, themed)
        for pattern in themed:
            for item in sorted(root.glob(pattern)):
                real = _follow(image, offset, root, str(item.relative_to(root)))
                if real is not None:
                    candidates.append(real)
        for kind in ("svg", "png"):
            real = _follow(image, offset, root, f"{name}.{kind}")
            if real is not None:
                candidates.append(real)
    found.icon = _best_icon(candidates)
    if found.icon is None:
        real = _follow(image, offset, root, ".DirIcon")
        if real is not None:
            # .DirIcon has no extension; name it by what it is so the theme can read it.
            kind = "png" if png_size(real) else "svg" if _is_svg(real) else ""
            if kind:
                named = workdir / f"diricon.{kind}"
                shutil.copyfile(real, named)
                found.icon = named
    return found


def _icon_root() -> Path:
    return data_home() / "icons" / "hicolor"


def install_icon(source: Path, name: str) -> str:
    """Copy ``source`` into the user's icon theme as ``name``. Returns ``name``, or "" if it cannot."""

    if source.suffix == ".svg" and _is_svg(source):
        folder, kind = "scalable", "svg"
    else:
        width = png_size(source)
        if not width:
            return ""
        size = next((size for size in _SIZES if width >= size), _SIZES[-1])
        folder, kind = f"{size}x{size}", "png"
    remove_icon(name)
    destination = _icon_root() / folder / "apps"
    destination.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(source, destination / f"{name}.{kind}")
    return name


def remove_icon(name: str) -> None:
    root = _icon_root()
    for folder in ("scalable", *(f"{size}x{size}" for size in _SIZES)):
        for kind in ("svg", "png"):
            (root / folder / "apps" / f"{name}.{kind}").unlink(missing_ok=True)
