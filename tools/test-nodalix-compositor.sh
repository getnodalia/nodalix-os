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
grep -Fxq 'ExecStart=/usr/lib/nodalix/shell/nodalix-quick --local-send-service' "$NODALIX_TEST_STAGE/usr/lib/systemd/user/nodalix-share.service"
test -f "$NODALIX_TEST_STAGE/usr/share/xdg-desktop-portal/portals/nodalix-capture.portal"
test -f "$NODALIX_TEST_STAGE/usr/share/dbus-1/services/org.freedesktop.impl.portal.desktop.nodalix.capture.service"
test ! -e "$NODALIX_TEST_STAGE/usr/share/xdg-desktop-portal/portals/nodalix.portal"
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
export GSETTINGS_BACKEND=memory
log="$XDG_RUNTIME_DIR/engine.log"
RUST_LOG=info,nodalix_compositor::frost=debug "$dir/nodalix-compositor" --nested --spawn "$dir/nodalix-panel" --spawn "$dir/nodalix-dock" >"$log" 2>&1 &
engine=$!
trap 'cat "$log"; if kill -0 "$engine" 2>/dev/null; then kill "$engine"; fi' EXIT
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
# The only socket in this private runtime belongs to the engine under test.
# Use an ordinary Wayland client and check configured dimensions, not just PIDs.
socket=$(find "$XDG_RUNTIME_DIR" -maxdepth 1 -type s -name 'wayland-*' -print -quit)
test -S "$socket"
export WAYLAND_DISPLAY="${socket##*/}"
GDK_BACKEND=wayland GSK_RENDERER=cairo GTK_A11Y=none python3 - <<'PYCLIENT' &
import gi, os
from pathlib import Path
gi.require_version("Gtk", "4.0")
from gi.repository import Gtk, GLib
Gtk.init()
window = Gtk.Window(title="Prueba de ventanas")
window.set_decorated(False)
window.set_default_size(360, 240)
size = Path(os.environ["XDG_RUNTIME_DIR"]) / "configured"
def record():
    w, h = window.get_width(), window.get_height()
    if w and h:
        tmp = size.with_suffix(".tmp")
        tmp.write_text(f"{w} {h}\n")
        tmp.replace(size)
        focus = size.with_name("activated")
        tmp.write_text("active" if window.is_active() else "inactive")
        tmp.replace(focus)
    return True
GLib.timeout_add(60, record)
window.present()
GLib.MainLoop().run()
PYCLIENT
client=$!
read -r width height < <(xdotool getwindowgeometry --shell "$window" | awk -F= '/^WIDTH=/ {w=$2} /^HEIGHT=/ {print w,$2}')
await_size() {
    local i
    for i in {1..100}; do
        kill -0 "$engine" "$client"
        if grep -Fqx "$1 $2" "$XDG_RUNTIME_DIR/configured" 2>/dev/null; then return; fi
        sleep 0.06
    done
    echo "Expected $1 x $2, got $(cat "$XDG_RUNTIME_DIR/configured")" >&2
    exit 1
}
await_activation() {
    local i
    for i in {1..100}; do
        kill -0 "$engine" "$client"
        if grep -Fqx "$1" "$XDG_RUNTIME_DIR/activated" 2>/dev/null; then return; fi
        sleep 0.06
    done
    echo "Expected client activation: $1" >&2
    exit 1
}
await_size 360 240
await_activation active
xdotool key --delay 80 alt+m
await_activation inactive
xdotool key --delay 80 alt+Tab
await_activation active
await_size 360 240
xdotool key --delay 80 alt+Left
await_size "$(((width - 24) / 2))" "$((height - 32 - 16))"
xdotool key --delay 80 alt+shift+Up
await_size "$(((width - 24) / 2))" "$(((height - 32 - 24) / 2))"
xdotool key --delay 80 alt+Up
await_size "$width" "$((height - 32))"
xdotool key --delay 80 alt+f
await_size "$width" "$height"
xdotool key --delay 80 alt+f
await_size "$width" "$((height - 32))"
xdotool key --delay 80 alt+Down
await_size 360 240
sleep 0.4
# Move the selected client away without following. Re-enter its workspace
# and move it again without touching the pointer: the new selection must work.
xdotool key --delay 80 alt+w
for pass in 1 2; do
    xdotool key --delay 80 shift+Page_Down
    await_activation inactive
    xdotool key --delay 80 Page_Down
    await_activation active
    await_size 360 240
done
xdotool key Escape
sleep 0.4
echo 'Verified two moves and restored overview selection on Wayland.'
# A menu must reach the GPU blur path on llvmpipe. A wallpaper fallback alone
# is not sufficient. Open the two real panel buttons and dismiss each view.
for name in quick clock spotlight; do
    x=$((width - 26))
    if [[ $name == clock ]]; then x=$((width / 2)); fi
    xdotool mousemove --window "$window" "$x" 16
    sleep 0.2
    if [[ $name == spotlight ]]; then
        xdotool key --delay 80 alt+space
    else
        xdotool click 1
    fi
    for i in {1..100}; do
        if grep -Fq "filtered $name backdrop" "$log"; then break; fi
        sleep 0.1
    done
    grep -Fq "filtered $name backdrop" "$log"
    xdotool key Escape
    sleep 0.4
done
kill "$client"
wait "$client" || [[ $? == 143 ]]
echo 'Verified native Wayland geometry, fullscreen restore, menu blur and panel input.'
# More clients than even the largest page. Observe the actual GTK activation,
# including after cancelling, without depending on the order of Wayland commits.
GDK_BACKEND=wayland GSK_RENDERER=cairo GTK_A11Y=none python3 - <<'PYSWITCH' &
import gi, os
from pathlib import Path
gi.require_version("Gtk", "4.0")
from gi.repository import Gtk, GLib
Gtk.init()
windows = []
for number in range(26):
    item = Gtk.Window(title=f"Ventana {number}")
    item.set_decorated(False)
    item.set_default_size(144, 96)
    windows.append(item)
    item.present()
ready = Path(os.environ["XDG_RUNTIME_DIR"]) / "switcher-focus"
def record():
    active = [i for i, win in enumerate(windows) if win.is_active()]
    if len(active) == 1 and all(win.get_width() > 0 for win in windows):
        tmp = ready.with_suffix(".tmp")
        tmp.write_text(str(active[0]))
        tmp.replace(ready)
    return True
GLib.timeout_add(60, record)
GLib.MainLoop().run()
PYSWITCH
many=$!
focus="$XDG_RUNTIME_DIR/switcher-focus"
await_choice() {
    local i current
    for i in {1..100}; do
        kill -0 "$engine" "$many"
        if [[ -s $focus ]]; then
            current=$(cat "$focus")
            if [[ $1 == any || ( $1 == same && $current == "$first" ) || ( $1 == other && $current != "$first" ) ]]; then
                return 0
            fi
        fi
        sleep 0.06
    done
    echo "Expected switcher activation $1 after $i checks" >&2
    exit 1
}
first=
await_choice any
sleep 0.5
first=$(cat "$focus")
xdotool keydown Alt_L key Tab key End
sleep 0.4
xdotool key Escape keyup Alt_L
sleep 0.3
await_choice same
xdotool keydown Alt_L key Tab key End
sleep 0.4
xdotool keyup Alt_L
await_choice other
xdotool key --delay 80 alt+Tab
await_choice same
kill "$many"
wait "$many" || [[ $? == 143 ]]
echo 'Verified cancellation, last page and recent order with 26 native Wayland windows.'
# This is the private bus and Wayland socket of the test desktop.
"$dir/nodalix-notifications" &
notices=$!
python3 - <<'PYNOTICE'
from gi.repository import Gio, GLib
import time
bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
name = "org.freedesktop.Notifications"
path = "/os/nodalix/Notifications"
private = "os.nodalix.Notifications"
def call(where, interface, method, params=None):
    return bus.call_sync(name, where, interface, method, params, None,
                         Gio.DBusCallFlags.NO_AUTO_START, 2000, None).unpack()
def newest():
    return call(path, private, "Newest")[0]
for attempt in range(100):
    try:
        initial = newest()
        break
    except GLib.Error:
        time.sleep(0.05)
else:
    raise RuntimeError("The notification service did not start")
assert initial == 0
args = GLib.Variant("(susssasa{sv}i)", ("Prueba", 0, "", "Aviso", "Ejemplo", [], {}, 0))
notice = call("/org/freedesktop/Notifications", name, "Notify", args)[0]
for attempt in range(100):
    timestamp = newest()
    if timestamp > 0:
        break
    time.sleep(0.05)
assert timestamp > 0
rows = call(path, private, "History")[0]
assert len(rows) == 1 and rows[0][0] == notice and rows[0][4] == timestamp
call(path, private, "Clear")
assert newest() == 0
print("Verified timestamp-only notification reads, history and clear on a private D-Bus session.")
PYNOTICE
kill "$notices"
wait "$notices" || [[ $? == 143 ]]
xdotool key --delay 80 alt+shift+e
wait "$engine"
trap - EXIT
echo 'Native desktop started, opened and closed the launcher, and exited cleanly.'
CHECK
