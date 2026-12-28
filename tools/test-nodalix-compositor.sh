#!/usr/bin/env bash
# Native shell checks run as the unprivileged builder, with no seat, GDM or GNOME Shell.
set -euo pipefail
cd "$(dirname "$0")/../compositor"
[[ $EUID -ne 0 ]] || { echo "Run the native checks as a regular user" >&2; exit 1; }
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
export CARGO_TARGET_DIR="$scratch/target" CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cargo build --locked --workspace

# Exercise the exact tree used by the independent session package. The compositor
# checks the identity of adjacent executables, so their location matters.
export NODALIX_TEST_STAGE="$scratch/stage"
mkdir "$NODALIX_TEST_STAGE"
bash packaging/stage.sh "$CARGO_TARGET_DIR/debug" "$NODALIX_TEST_STAGE"
session="$NODALIX_TEST_STAGE/usr/share/wayland-sessions/nodalix-native.desktop"
grep -Fxq 'Exec=/usr/lib/nodalix/shell/nodalix-compositor --session' "$session"
test -f "$NODALIX_TEST_STAGE/etc/pam.d/nodalix-lock"
test -f "$NODALIX_TEST_STAGE/usr/share/xdg-desktop-portal/portals/nodalix.portal"
test ! -e "$NODALIX_TEST_STAGE/usr/share/wayland-sessions/nodalix.desktop"
# Compile the staged settings in a private directory, including real desktop schemas.
schemas="$NODALIX_TEST_STAGE/usr/share/glib-2.0/schemas"
cp /usr/share/glib-2.0/schemas/*.xml "$schemas/"
glib-compile-schemas --strict "$schemas"
export GSETTINGS_SCHEMA_DIR="$schemas"
test "$(GSETTINGS_BACKEND=memory gsettings get org.gnome.desktop.interface icon-theme)" = "'Nodalix-Icons'"

# Isolate dconf, the session bus and the display. Nothing should address a real seat.
unset WAYLAND_DISPLAY WAYLAND_SOCKET DISPLAY NODALIX_OPEN_SHELL NODALIX_LAUNCHER NODALIX_SESSION
export HOME="$scratch/home" XDG_RUNTIME_DIR="$scratch/run" XDG_CONFIG_HOME="$scratch/config"
export XDG_DATA_HOME="$scratch/data" XDG_CACHE_HOME="$scratch/cache" LIBGL_ALWAYS_SOFTWARE=1
mkdir -m 700 "$HOME" "$XDG_RUNTIME_DIR" "$XDG_CONFIG_HOME" "$XDG_DATA_HOME" "$XDG_CACHE_HOME"
timeout 70s dbus-run-session -- xvfb-run -a -s '-screen 0 1280x800x24' bash -eu -o pipefail <<'CHECK'
dir="$NODALIX_TEST_STAGE/usr/lib/nodalix/shell"
"$dir/nodalix-compositor" --nested --spawn "$dir/nodalix-panel" --spawn "$dir/nodalix-dock" &
engine=$!
trap 'if kill -0 "$engine" 2>/dev/null; then kill "$engine"; fi' EXIT
has_part() {
    local child
    for child in $(cat "/proc/$engine/task/$engine/children"); do
        if [[ /proc/$child/exe -ef "$dir/$1" ]]; then return 0; fi
    done
    return 1
}
await_part() {
    local i
    for i in {1..100}; do
        kill -0 "$engine"
        if has_part "$1"; then return 0; fi
        sleep 0.1
    done
    echo "$1 never started" >&2
    exit 1
}
await_part nodalix-panel
await_part nodalix-dock
window=$(xdotool search --sync --onlyvisible --name '^Nodalix$' | head -n 1)
xdotool windowfocus --sync "$window"
xdotool key --delay 80 alt+space
await_part nodalix-launcher
sleep 1
has_part nodalix-launcher
xdotool key Escape
for i in {1..80}; do
    if ! has_part nodalix-launcher; then break; fi
    sleep 0.1
done
if has_part nodalix-launcher; then echo 'Launcher did not dismiss' >&2; exit 1; fi
has_part nodalix-panel
has_part nodalix-dock
xdotool key --delay 80 alt+shift+e
wait "$engine"
trap - EXIT
echo 'Native desktop started, opened and closed the launcher, and exited cleanly.'
CHECK
