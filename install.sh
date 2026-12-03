#!/usr/bin/env bash
set -euo pipefail

repo="${NODALIX_REPOSITORY:-getnodalia/nodalix-os}"
channel="${NODALIX_CHANNEL:-stable}"

say() { printf '\033[1;36m::\033[0m %s\n' "$*"; }
die() { printf '\033[1;31mError:\033[0m %s\n' "$*" >&2; exit 1; }

[[ -e /etc/arch-release ]] || die "Este instalador requiere Arch Linux."
[[ "$channel" == "stable" || "$channel" == "beta" ]] || die "NODALIX_CHANNEL debe ser stable o beta."
command -v curl >/dev/null || die "Falta curl."
command -v python3 >/dev/null || die "Falta Python."
command -v bsdtar >/dev/null || die "Falta bsdtar (libarchive)."
command -v pacman >/dev/null || die "Falta pacman."

if [[ $EUID -eq 0 ]]; then
    as_root=()
elif command -v sudo >/dev/null; then
    as_root=(sudo)
else
    die "Ejecuta el instalador como root o instala sudo."
fi

work=$(mktemp -d -t nodalix-install.XXXXXX)
trap 'rm -rf -- "$work"' EXIT

say "Buscando la versión más reciente de Nodalix ($channel)…"
# The REST API answers only 60 anonymous requests an hour per IP address, which a shared network
# spends without trying, so the releases are read from GitHub's own pages first (they have no such
# limit) and the API is only the fallback.
release_tag=""
manifest_url=""
if curl -fsSL --proto '=https' --proto-redir '=https' \
    "https://github.com/$repo/releases.atom" -o "$work/releases.atom"; then
    tags=$(python3 - "$repo" "$channel" "$work/releases.atom" <<'PY' || true
import pathlib, re, sys
import urllib.parse
from xml.etree import ElementTree

repo, channel, path = sys.argv[1:4]
if not re.fullmatch(r"[A-Za-z0-9._-]+/[A-Za-z0-9._-]+", repo):
    raise SystemExit(1)
root = ElementTree.fromstring(pathlib.Path(path).read_bytes())
prefix = f"/{repo}/releases/tag/".lower()
for entry in root.findall("{http://www.w3.org/2005/Atom}entry"):
    link = entry.find("{http://www.w3.org/2005/Atom}link")
    parsed = urllib.parse.urlparse(link.get("href", "") if link is not None else "")
    if parsed.scheme != "https" or parsed.hostname != "github.com" or not parsed.path.lower().startswith(prefix):
        continue
    tag = urllib.parse.unquote(parsed.path[len(prefix):])
    if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._+-]{0,127}", tag):
        continue
    # The feed does not say which releases are pre-releases: their version does.
    if channel == "stable" and "-" in tag:
        continue
    print(tag)
PY
)
    for tag in $tags; do
        url="https://github.com/$repo/releases/download/$tag/nodalix-manifest.json"
        if curl -fsILo /dev/null --proto '=https' --proto-redir '=https' "$url"; then
            release_tag=$tag
            manifest_url=$url
            break
        fi
    done
fi

if [[ -z "$release_tag" ]]; then
    curl -fsSL --proto '=https' --proto-redir '=https' -H 'Accept: application/vnd.github+json' \
        "https://api.github.com/repos/$repo/releases?per_page=30" \
        -o "$work/releases.json"

    selection=$(python3 - "$channel" "$work/releases.json" <<'PY'
import json, pathlib, sys

channel = sys.argv[1]
releases = json.loads(pathlib.Path(sys.argv[2]).read_text(encoding="utf-8"))
for release in releases:
    if release.get("draft") or (channel == "stable" and release.get("prerelease")):
        continue
    manifest = next((asset for asset in release.get("assets", []) if asset.get("name") == "nodalix-manifest.json"), None)
    if manifest:
        print(f"{release['tag_name']}\t{manifest['browser_download_url']}")
        break
else:
    raise SystemExit("No compatible Nodalix release with a manifest was found")
PY
    ) || die "No se encontró una versión compatible."

    release_tag=${selection%%$'\t'*}
    manifest_url=${selection#*$'\t'}
fi
say "Descargando Nodalix $release_tag…"
curl -fsSL --proto '=https' --proto-redir '=https' "$manifest_url" -o "$work/nodalix-manifest.json"

signature_required=$(python3 - "$work/nodalix-manifest.json" <<'PY'
import json, pathlib, sys

manifest = json.loads(pathlib.Path(sys.argv[1]).read_text(encoding="utf-8"))
managed_kernel = any(item.get("package") == "linux-nodalix" for item in manifest.get("components", []))
if managed_kernel or manifest.get("signing"):
    if manifest.get("signing") != {"algorithm": "minisign", "signature_asset": "nodalix-manifest.json.minisig"}:
        raise SystemExit("Invalid release signature metadata")
    print("yes")
else:
    print("no")
PY
) || die "El manifiesto no contiene una firma válida para este lanzamiento."
# The manifest must not decide whether it needs a signature: when this system
# already trusts a Nodalix release key, an unsigned manifest is always refused.
if [[ "$signature_required" != yes && -f "${NODALIX_RELEASE_PUBLIC_KEY_FILE:-/usr/share/nodalix/keys/release.pub}" ]]; then
    die "El manifiesto de este lanzamiento no está firmado."
fi
if [[ "$signature_required" == yes ]]; then
    release_key=$(realpath -e -- "${NODALIX_RELEASE_PUBLIC_KEY_FILE:-/usr/share/nodalix/keys/release.pub}") \
        || die "Falta la clave pública de confianza de Nodalix."
    [[ -f "$release_key" ]] || die "La clave pública de Nodalix no es un archivo."
    command -v minisign >/dev/null || die "Falta minisign para comprobar la firma de Nodalix."
    curl -fsSL --proto '=https' --proto-redir '=https' \
        "https://github.com/$repo/releases/download/$release_tag/nodalix-manifest.json.minisig" \
        -o "$work/nodalix-manifest.json.minisig"
    minisign -Vm "$work/nodalix-manifest.json" -p "$release_key" \
        || die "No se pudo verificar la firma de Nodalix."
fi

python3 - "$work/nodalix-manifest.json" "$work/assets.tsv" <<'PY'
import json, pathlib, platform, re, subprocess, sys

manifest = json.loads(pathlib.Path(sys.argv[1]).read_text(encoding="utf-8"))
if manifest.get("schema") != 1 or manifest.get("schema_version") != 1:
    raise SystemExit("Unsupported Nodalix manifest schema")
if manifest.get("arch", "x86_64") not in ("any", platform.machine()):
    raise SystemExit("The release architecture does not match this computer")
lines = []
for item in manifest.get("components", []):
    package = str(item.get("package", ""))
    if not re.fullmatch(r"[A-Za-z0-9_@+][A-Za-z0-9_@+.-]*", package):
        raise SystemExit("Unsafe package name in release manifest")
    if not item.get("required") and subprocess.run(
        ["pacman", "-Q", "--", package],
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    ).returncode != 0:
        continue
    asset = str(item.get("asset", ""))
    digest = str(item.get("sha256", "")).lower()
    if not re.fullmatch(r"[A-Za-z0-9_@+.-]+\.pkg\.tar\.zst", asset) or not re.fullmatch(r"[0-9a-f]{64}", digest):
        raise SystemExit("Unsafe component metadata in release manifest")
    lines.append(f"{asset}\t{digest}")
if not lines:
    raise SystemExit("The release has no required components")
pathlib.Path(sys.argv[2]).write_text("\n".join(lines) + "\n", encoding="utf-8")
PY

packages=()
while IFS=$'\t' read -r asset digest; do
    destination="$work/$asset"
    curl -fL --proto '=https' --proto-redir '=https' \
        "https://github.com/$repo/releases/download/$release_tag/$asset" -o "$destination"
    printf '%s  %s\n' "$digest" "$destination" | sha256sum --check --status \
        || die "La verificación de $asset ha fallado."
    packages+=("$destination")
done < "$work/assets.tsv"

say "Instalando dependencias oficiales…"
# Resolve the checked local packages, including their split-package providers.
# Do a full Arch upgrade; never leave GNOME/Mutter partially upgraded.
mapfile -t official_dependencies < <(python3 - "${packages[@]}" <<'PYDEPS'
import re,subprocess,sys
rows=[subprocess.check_output(['bsdtar','-xOf',p,'.PKGINFO'],text=True) for p in sys.argv[1:]]
provided={re.split('[<>=]',line.split(' = ',1)[1])[0] for row in rows for line in row.splitlines() if line.startswith(('pkgname = ','provides = '))}
print('\n'.join(sorted({line.split(' = ',1)[1] for row in rows for line in row.splitlines() if line.startswith('depend = ') and re.split('[<>=]',line.split(' = ',1)[1])[0] not in provided})))
PYDEPS
)
[[ ${#official_dependencies[@]} -gt 0 ]] || die "No se pudieron resolver las dependencias."
"${as_root[@]}" pacman -Syu --needed --noconfirm "${official_dependencies[@]}"

say "Instalando Nodalix $release_tag…"
"${as_root[@]}" pacman -U --needed --noconfirm --ask 4 "${packages[@]}"
"${as_root[@]}" systemctl enable --now nodalix-update-check.timer
systemctl --user daemon-reload || true
"${as_root[@]}" nodalix-gnome-migrate --system
systemctl --user enable nodalix-phone-link.service || true

if [[ -x /usr/lib/nodalix-phone-link/migrate-user ]]; then
    /usr/lib/nodalix-phone-link/migrate-user || true
elif [[ -f "$HOME/.config/iphonebridge/local.env" ]]; then
    systemctl --user start nodalix-phone-link.service || true
fi

case ":${XDG_CURRENT_DESKTOP:-}:" in
    *:GNOME:*|*:gnome:*) nodalix-gnome-migrate ;;
esac

if [[ ${NODALIX_SKIP_HARDWARE_PROFILE:-0} != 1 ]]; then
    say "Seleccionando repositorios y kernel según el hardware…"
    "${as_root[@]}" nodalix-hardware-profile apply
fi

say "Nodalix $release_tag está instalado. Cierra sesión y vuelve a entrar para completar la integración."
