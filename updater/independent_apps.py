#!/usr/bin/python3
"""Update the apps that ship with Nodalix but follow their own releases (Brújula).

The source is the signed [nodalix] repository, read directly: installed systems do not need it in
pacman.conf, so a repository outage can never block `pacman -Syu`. Nothing is installed unless the
database and the package are both signed by the Nodalix repository key and the version is newer
than the installed one. Only the listed packages are ever installed from it.
"""
from __future__ import annotations

import hashlib
import io
import json
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import urllib.error
import urllib.request
from pathlib import Path

PACKAGES = ("nodalix-brujula",)
REPOSITORY = "https://getnodalia.github.io/nodalix-os/x86_64"
KEYRING = Path("/usr/share/pacman/keyrings/nodalix.gpg")
FINGERPRINT = "3DE029728CDE1828E18B437930D356AC0F6AB1CF"
CACHE = Path("/var/cache/nodalix-updater")
PACMAN_LOCK = Path("/var/lib/pacman/db.lck")
FILENAME = re.compile(r"^[A-Za-z0-9][A-Za-z0-9_.+@:-]*\.pkg\.tar\.zst$")
VERSION = re.compile(r"^[A-Za-z0-9_.+:-]+$")
SHA256 = re.compile(r"^[a-f0-9]{64}$")
MAX_DATABASE = 8 * 1024 * 1024
MAX_PACKAGE = 400 * 1024 * 1024
# The exit status systemd retries (see nodalix-update-independent.service).
TEMPFAIL = 75


class IndependentError(RuntimeError):
    pass


class Offline(IndependentError):
    pass


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


def download(name: str, destination: Path, limit: int) -> None:
    """Fetch one repository object over HTTPS, without redirects and within a size limit."""
    request = urllib.request.Request(
        f"{REPOSITORY}/{name}", headers={"User-Agent": "Nodalix-Updater"}
    )
    try:
        opener = urllib.request.build_opener(_NoRedirect)
        with opener.open(request, timeout=60) as response, destination.open("xb") as output:
            total = 0
            while chunk := response.read(1024 * 1024):
                total += len(chunk)
                if total > limit:
                    raise IndependentError(f"{name} es más grande de lo esperado")
                output.write(chunk)
    except urllib.error.HTTPError as error:
        raise IndependentError(f"El repositorio respondió HTTP {error.code} a {name}") from error
    except (urllib.error.URLError, TimeoutError, ConnectionError) as error:
        raise Offline(f"No se pudo llegar al repositorio de Nodalix: {error}") from error


def verify(signature: Path, payload: Path) -> None:
    """Accept only a signature made by the Nodalix repository key."""
    if not KEYRING.is_file():
        raise IndependentError("Falta el llavero de Nodalix (paquete nodalix-keyring)")
    result = subprocess.run(
        ["/usr/bin/gpgv", "--status-fd", "1", "--keyring", str(KEYRING), str(signature), str(payload)],
        capture_output=True, text=True, timeout=300,
    )
    signers = [
        line.split()[-1] for line in result.stdout.splitlines()
        if line.startswith("[GNUPG:] VALIDSIG ")
    ]
    if result.returncode or signers != [FINGERPRINT]:
        raise IndependentError(f"Firma no válida en {payload.name}")


def published(blob: bytes) -> dict[str, dict]:
    """The entries of the signed database for the packages handled here."""
    found: dict[str, dict] = {}
    try:
        with tarfile.open(fileobj=io.BytesIO(blob), mode="r:*") as archive:
            for member in archive:
                if not member.isfile() or not member.name.endswith("/desc"):
                    continue
                if member.size > 65536:
                    raise IndependentError("Entrada demasiado grande en la base de datos")
                stream = archive.extractfile(member)
                body = stream.read().decode("utf-8") if stream else ""
                fields = {
                    key: value.strip() for key, value in re.findall(
                        r"%([A-Z0-9_]+)%\n(.*?)(?=\n%[A-Z0-9_]+%\n|\Z)", body, re.DOTALL
                    )
                }
                name = fields.get("NAME", "")
                if name not in PACKAGES:
                    continue
                entry = {
                    "version": fields.get("VERSION", ""),
                    "filename": fields.get("FILENAME", ""),
                    "sha256": fields.get("SHA256SUM", "").lower(),
                    "size": fields.get("CSIZE", ""),
                }
                if (
                    name in found
                    or not VERSION.fullmatch(entry["version"])
                    or not FILENAME.fullmatch(entry["filename"])
                    or not SHA256.fullmatch(entry["sha256"])
                    or not entry["size"].isdecimal()
                    or not 0 < int(entry["size"]) <= MAX_PACKAGE
                ):
                    raise IndependentError(f"Entrada no válida para {name}")
                entry["size"] = int(entry["size"])
                found[name] = entry
    except (tarfile.TarError, UnicodeError) as error:
        raise IndependentError("Base de datos del repositorio dañada") from error
    return found


def installed_version(package: str) -> str | None:
    result = subprocess.run(["/usr/bin/pacman", "-Q", "--", package], capture_output=True, text=True)
    parts = result.stdout.split()
    return parts[1] if result.returncode == 0 and len(parts) == 2 else None


def newer(candidate: str, current: str) -> bool:
    result = subprocess.run(
        ["/usr/bin/vercmp", candidate, current], capture_output=True, text=True, check=True
    )
    return int(result.stdout.strip()) > 0


def package_info(path: Path) -> dict[str, list[str]]:
    result = subprocess.run(
        ["/usr/bin/bsdtar", "-xOqf", str(path), ".PKGINFO"],
        capture_output=True, text=True, check=True,
    )
    info: dict[str, list[str]] = {}
    for line in result.stdout.splitlines():
        key, separator, value = line.partition(" = ")
        if separator:
            info.setdefault(key, []).append(value)
    return info


def outdated_dependencies(depends: list[str]) -> list[str]:
    """Installed packages too old for the new app.

    Letting `pacman -U` upgrade them would be a partial upgrade, so the app waits for the next
    system update instead. Dependencies that are not installed at all are left to pacman.
    """
    if not depends:
        return []
    result = subprocess.run(["/usr/bin/pacman", "-T", "--", *depends], capture_output=True, text=True)
    return [
        wanted for wanted in result.stdout.split()
        if installed_version(re.split(r"[<>=]", wanted, maxsplit=1)[0]) is not None
    ]


def database(work: Path) -> dict[str, dict]:
    download("nodalix.db", work / "nodalix.db", MAX_DATABASE)
    download("nodalix.db.sig", work / "nodalix.db.sig", 32768)
    verify(work / "nodalix.db.sig", work / "nodalix.db")
    return published((work / "nodalix.db").read_bytes())


def pending(work: Path) -> list[dict]:
    installed = {name: installed_version(name) for name in PACKAGES}
    if not any(installed.values()):
        return []
    entries = database(work)
    return [
        {"package": name, "installed": current, **entries[name]}
        for name, current in installed.items()
        if current and name in entries and newer(entries[name]["version"], current)
    ]


def install(row: dict, work: Path) -> None:
    package = work / row["filename"]
    if shutil.disk_usage(work).free < row["size"] + 256 * 1024**2:
        raise IndependentError("No hay espacio libre suficiente")
    download(row["filename"], package, row["size"])
    signature = work / "package.sig"
    signature.unlink(missing_ok=True)
    download(row["filename"] + ".sig", signature, 32768)
    with package.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    if package.stat().st_size != row["size"] or digest != row["sha256"]:
        raise IndependentError(f"{row['filename']} no coincide con la base de datos firmada")
    verify(signature, package)
    info = package_info(package)
    if info.get("pkgname") != [row["package"]] or info.get("pkgver") != [row["version"]]:
        raise IndependentError(f"{row['filename']} no es el paquete anunciado")
    old = outdated_dependencies(info.get("depend", []))
    if old:
        raise IndependentError(
            f"{row['package']} {row['version']} necesita {', '.join(old)}: "
            "se instalará después de actualizar el sistema"
        )
    if PACMAN_LOCK.exists():
        raise Offline("El gestor de paquetes está ocupado; se reintentará")
    subprocess.run(["/usr/bin/pacman", "-U", "--noconfirm", "--needed", "--", str(package)], check=True)
    print(f"{row['package']} actualizado: {row['installed']} -> {row['version']}", flush=True)


def main(argv: list[str]) -> int:
    if argv not in (["check"], ["update"]):
        print("Uso: independent_apps.py {check|update}", file=sys.stderr)
        return 2
    if argv == ["update"] and os.geteuid() != 0:
        print("Se requiere autenticación de administrador", file=sys.stderr)
        return 1
    parent = CACHE if argv == ["update"] else None
    try:
        if parent:
            parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(prefix="independent-", dir=parent) as directory:
            work = Path(directory)
            rows = pending(work)
            if argv == ["check"]:
                print(json.dumps({"updates": [
                    {key: row[key] for key in ("package", "installed", "version")} for row in rows
                ]}))
                return 0
            for row in rows:
                install(row, work)
            if not rows:
                print("Las apps independientes están al día.")
            return 0
    except Offline as error:
        print(str(error), file=sys.stderr)
        return TEMPFAIL
    except (IndependentError, OSError, subprocess.SubprocessError) as error:
        print(str(error), file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
