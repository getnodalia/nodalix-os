#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Nested test window only. No login service, user session, or system configuration.
set -euo pipefail
if (( EUID == 0 || $# != 0 )) || [[ -z ${WAYLAND_DISPLAY:-} || -z ${XDG_RUNTIME_DIR:-} ]]; then
    echo 'Start the preview without arguments as a regular user inside Wayland.' >&2
    exit 1
fi
command -v sway >/dev/null || { echo 'The nested test window needs sway.' >&2; exit 1; }
cd "$(dirname "$0")/../compositor"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
cargo build --locked --bin nodalix-login
export NODALIX_LOGIN_PREVIEW="$(cd "$CARGO_TARGET_DIR/debug" && pwd)/nodalix-login"
unset GREETD_SOCK NODALIX_SESSION SWAYSOCK I3SOCK WAYLAND_SOCKET
export WLR_BACKENDS=wayland WLR_WL_OUTPUTS=1
temp=$(mktemp -d)
trap 'rm -rf -- "$temp"' EXIT
cat > "$temp/preview.conf" <<'CONFIG'
xwayland disable
bindsym Mod4+Shift+e exit
exec "$NODALIX_LOGIN_PREVIEW" --preview
CONFIG
sway --config "$temp/preview.conf"
