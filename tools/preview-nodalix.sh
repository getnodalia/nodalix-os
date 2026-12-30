#!/usr/bin/env bash
# Preview Nodalix on an existing graphical desktop, without starting a session agent.
set -euo pipefail
[[ $(uname -s) == Linux && $EUID -ne 0 && -n ${DISPLAY:-}${WAYLAND_DISPLAY:-} ]] || {
    echo 'Start the preview as a regular user inside a Linux desktop.' >&2
    exit 1
}
cd "$(dirname "$0")/../compositor"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
cargo build --locked --release --workspace
bin=$(cd "$CARGO_TARGET_DIR/release" && pwd)
unset NODALIX_SESSION NODALIX_OPEN_SHELL
exec dbus-run-session -- "$bin/nodalix-compositor" --nested \
  --spawn "$bin/nodalix-panel" --spawn "$bin/nodalix-dock" --spawn "$bin/nodalix-notifications"
