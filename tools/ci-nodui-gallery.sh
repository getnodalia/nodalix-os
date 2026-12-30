#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# The freshly installed packages on the native Wayland desktop, in an isolated
# X server. No login, host session, real home directory or credential prompt.
set -euo pipefail
[[ ${NODALIX_CI_CONTAINER:-} == 1 && ${NODALIX_CI_FRESH:-} == 1 && $EUID -eq 0 ]]
[[ -f /.dockerenv || -f /run/.containerenv ]]
pacman -S --needed --noconfirm base-devel rust git pkgconf wayland libxkbcommon mesa \
    libinput seatd systemd-libs pam libglvnd dconf dbus xorg-server-xvfb xorg-xauth xdotool ffmpeg
scratch=$(mktemp -d)
evidence=/src/dist/migration-evidence
finish() {
    local shot
    for shot in "$scratch"/shots/*.{jpg,mp4}; do
        if [[ -f $shot && ! -L $shot ]]; then
            install -m644 "$shot" "$evidence/"
        fi
    done
    rm -rf -- "$scratch"
}
trap finish EXIT
chown migration-test "$scratch"
install -d -m700 -o migration-test "$scratch"/{home,run,shots}
runuser -u migration-test -- env -i PATH=/usr/bin USER=migration-test LOGNAME=migration-test \
    HOME="$scratch/home" XDG_RUNTIME_DIR="$scratch/run" QA="$scratch" LANG=es_ES.UTF-8 \
    LIBGL_ALWAYS_SOFTWARE=1 CARGO_PROFILE_DEV_DEBUG=0 CARGO_TARGET_DIR="$scratch/target" \
    bash -euo pipefail <<'GALLERY'
cd /src/compositor
cargo build --locked --workspace
mkdir "$QA/stage"
bash packaging/stage.sh "$CARGO_TARGET_DIR/debug" "$QA/stage"
cd "$HOME"
mkdir Documentos Imágenes Descargas
art=/usr/share/backgrounds/nodalix/static
cp "$art"/nodalix-{paramo,umbria,caliza}.jpg Imágenes/
printf 'Nodalix 0.8.0\n\nFondos de escritorio\n\nCaliza\nUmbría\nPáramo\n' > Documentos/Fondos.txt
export NODALIX_WALLPAPER="$art/nodalix-paramo.jpg" GSETTINGS_BACKEND=memory
timeout 240s dbus-run-session -- xvfb-run -a -s '-screen 0 1600x1000x24 -nolisten tcp' bash -euo pipefail <<'DISPLAY_TEST'
dir="$QA/stage/usr/lib/nodalix/shell"
"$dir/nodalix-compositor" --nested --spawn "$dir/nodalix-panel" --spawn "$dir/nodalix-dock" &
engine=$!
trap 'if kill -0 "$engine" 2>/dev/null; then kill "$engine"; fi' EXIT
win=$(timeout 30s xdotool search --sync --onlyvisible --name '^Nodalix$' | head -n 1)
xdotool windowmove "$win" 0 0 windowsize "$win" 1440 900 windowfocus --sync "$win"
xdotool mousemove --window "$win" 1320 765
sleep 3
read -r w h < <(xdotool getwindowgeometry --shell "$win" | awk -F= '/^WIDTH=/ {w=$2} /^HEIGHT=/ {print w,$2}')
socket=$(find "$XDG_RUNTIME_DIR" -maxdepth 1 -type s -name 'wayland-*' -print -quit)
test -S "$socket"
shot() {
    kill -0 "$engine"
    ffmpeg -nostdin -loglevel error -f x11grab -draw_mouse 0 -video_size "${w}x${h}" \
        -i "$DISPLAY+0,0" -frames:v 1 -q:v 2 -threads 1 -update 1 "$QA/shots/$1.jpg"
    test -s "$QA/shots/$1.jpg"
}
# Only record the isolated Xvfb with fixture data. Bound each recording even
# if a later check fails, and leave the browser and account dialogs out of it.
record() {
    ffmpeg -nostdin -loglevel error -f x11grab -framerate 30 -draw_mouse 0 \
        -video_size "${w}x${h}" -i "$DISPLAY+0,0" -t "$2" -c:v mpeg4 -threads 2 \
        -pix_fmt yuv420p -q:v 3 "$QA/shots/$1.mp4" &
    recorder=$!
    sleep 0.5
}
shot desktop
for panel in clock spotlight quick; do
    case "$panel" in
        quick) xdotool mousemove --window "$win" "$((w - 26))" 16 sleep 0.4 click 1 ;;
        clock) xdotool mousemove --window "$win" "$((w / 2))" 16 sleep 0.25 click 1 ;;
        spotlight) xdotool key --delay 80 alt+space ;;
    esac
    sleep 1.5
    if [[ $panel == quick ]]; then sleep 3; fi
    shot "$panel"
    xdotool key Escape
    sleep 0.5
done
record launcher 9
# Default Layout at this size: three pins, the grid and the bin. The 13px
# divider before the bin shifts the centre of the grid half a gap to the left.
cell=$((44 + 12))
grid_x=$((w / 2 + cell - 13 / 2))
xdotool mousemove --window "$win" "$grid_x" "$((h - 32))" sleep 0.4 click 1
sleep 1.5
shot grid
xdotool key --delay 80 ctrl+2
sleep 1
shot folders
# The clock can change in either capture. Compare the body and check the
# preference before sending Return so a regression never launches an app.
test "$(cat "$HOME/.local/state/nodalix/launcher-view")" = folders
body_digest() {
    ffmpeg -nostdin -loglevel error -i "$QA/shots/$1.jpg" -vf 'crop=iw:ih-160:0:160' -f hash -
}
test "$(body_digest grid)" != "$(body_digest folders)"
xdotool key Return
sleep 1
shot folder
test "$(body_digest folder)" != "$(body_digest folders)"
xdotool key Escape sleep 0.4 key --delay 80 ctrl+1 sleep 0.4 key Escape
test "$(cat "$HOME/.local/state/nodalix/launcher-view")" = grid
wait "$recorder"
sleep 0.6
xdotool mousemove --window "$win" "$((w - 18))" "$((h - 92))"
failed=0
for app in installer settings monitor archivador terminal vista calculator editor screenshot calendar reminders notes weather maps store; do
    args=()
    program=nodalix-$app
    case "$app" in
        installer) program=nodalix-settings; args=(--install) ;;
        settings) args=(--page appearance) ;;
        vista) args=("$HOME/Imágenes/nodalix-caliza.jpg") ;;
        editor) args=("$HOME/Documentos/Fondos.txt") ;;
    esac
    echo "Opening nodalix-$app on the private Wayland display"
    env -u DISPLAY WAYLAND_DISPLAY="${socket##*/}" XDG_SESSION_TYPE=wayland "$program" "${args[@]}" &
    pid=$!
    sleep 4
    shot "$app"
    if [[ $app == installer ]]; then
        # The installed system is in preview mode. No live medium or disk access.
        xdotool mousemove --window "$win" "$((w / 2 - 150))" "$((h / 2 + 184))" sleep 0.4 click 1
        sleep 1
        shot review
        xdotool mousemove --window "$win" "$((w - 18))" "$((h - 92))"
    fi
    if [[ $app == editor ]]; then
        record windows 20
        xdotool key alt+Up sleep 1
        shot expanded
        xdotool key alt+Down sleep 1 key alt+m sleep 1
        shot minimized
        xdotool key alt+Tab sleep 1
        shot restored
        env -u DISPLAY WAYLAND_DISPLAY="${socket##*/}" XDG_SESSION_TYPE=wayland \
            nodalix-vista "$HOME/Imágenes/nodalix-caliza.jpg" &
        buddy=$!
        sleep 3
        xdotool key --delay 80 alt+w sleep 1
        shot overview
        # Carry the right-hand window to the next workspace in the strip.
        xdotool mousemove --window "$win" "$((3 * w / 4))" "$((h / 2))" sleep 0.3 mousedown 1
        for step in {1..32}; do
            x=$((3 * w / 4 + (95 - w / 4) * step / 32))
            y=$((h / 2 + (95 - h / 2) * step / 32))
            xdotool mousemove --window "$win" "$x" "$y" sleep 0.023
        done
        xdotool sleep 0.3 mouseup 1
        sleep 1
        shot organized
        xdotool key Escape sleep 0.6 key --delay 80 alt+Page_Down sleep 1
        shot workspace
        xdotool key --delay 80 alt+Page_Up sleep 1
        shot first
        wait "$recorder"
        kill -TERM "$buddy"
        wait "$buddy" || [[ $? == 143 ]]
    fi
    result=0
    if kill -0 "$pid" 2>/dev/null; then
        kill -TERM "$pid"
        wait "$pid" || result=$?
        if [[ $result == 143 ]]; then result=0; fi
    else
        wait "$pid" || result=$?
    fi
    if (( result != 0 )); then
        echo "nodalix-$app exited with $result" >&2
        failed=1
    fi
    sleep 0.5
done
exit "$failed"
DISPLAY_TEST
GALLERY
