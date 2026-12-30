#!/usr/bin/env bash
# Build exactly the locked Wayland session. Never compile as the live account.
set -euo pipefail
stage=${1:?empty session staging path required}
root=$(cd "$(dirname "$0")/.." && pwd)
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
builder=()
if (( EUID == 0 )); then
    # The release job starts with a minimal Archiso container. Never install
    # compiler packages on a developer's workstation.
    if [[ -f /etc/arch-release && ( -e /.dockerenv || -e /run/.containerenv ) ]]; then
        pacman -S --needed --noconfirm base-devel rust git pkgconf wayland libxkbcommon mesa \
            libinput seatd systemd-libs pam libglvnd dconf dbus
    fi
    id -u nobody >/dev/null
    chown nobody "$scratch"
    builder=(runuser -u nobody --)
fi
mkdir -p "$stage"
(
    cd "$root/compositor"
    "${builder[@]}" env HOME="$scratch" CARGO_HOME="$scratch/cargo" CARGO_TARGET_DIR="$scratch/target" \
        CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
        cargo build --locked --release --workspace
    bash packaging/stage.sh "$scratch/target/release" "$stage"
)
strip --strip-unneeded "$stage"/usr/lib/nodalix/shell/nodalix-*
