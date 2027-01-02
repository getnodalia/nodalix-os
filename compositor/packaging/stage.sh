#!/usr/bin/env bash
# Stage a complete session under a package root. Never write into a running desktop.
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
bin=${1:?directory of compiled binaries required}
root=${2:?empty staging directory required}
[[ -d $root && $(cd "$root" && pwd -P) != / && ! -e $root/usr && ! -e $root/etc ]] || {
    echo 'Choose an empty staging directory.' >&2
    exit 1
}
parts=(compositor capture clock dock idle launcher lock login notifications osd panel polkit quick)
for part in "${parts[@]}"; do
    [[ -f $bin/nodalix-$part && -x $bin/nodalix-$part ]] || {
        echo "Incomplete Nodalix session: missing nodalix-$part" >&2
        exit 1
    }
done
for part in "${parts[@]}"; do
    install -Dm755 "$bin/nodalix-$part" "$root/usr/lib/nodalix/shell/nodalix-$part"
done

data=$here/data
install -Dm755 "$data/nodalix-appmenu" "$root/usr/lib/nodalix/shell/nodalix-appmenu"
# Ship the isolated greeter without enabling it or touching the GDM alias.
for name in greetd.toml sway.conf manager.py; do
    install -Dm644 "$data/login/$name" "$root/usr/lib/nodalix/login/$name"
done
for unit in nodalix-login.service nodalix-login-trial.target nodalix-login-once.service nodalix-native-seat.service; do
    install -Dm644 "$data/login/$unit" "$root/usr/lib/systemd/system/$unit"
done
install -Dm644 "$data/nodalix-share.service" "$root/usr/lib/systemd/user/nodalix-share.service"
share=$root/usr/share
install -Dm644 "$data/nodalix-lock.pam" "$root/etc/pam.d/nodalix-lock"
install -Dm644 "$data/portal/nodalix-capture.portal" "$share/xdg-desktop-portal/portals/nodalix-capture.portal"
install -Dm644 "$data/portal/nodalix-appearance.portal" "$share/xdg-desktop-portal/portals/nodalix-appearance.portal"
install -Dm644 "$data/portal/nodalix-portals.conf" "$share/xdg-desktop-portal/nodalix-portals.conf"
service=org.freedesktop.impl.portal.desktop.nodalix.capture.service
install -Dm644 "$data/portal/$service" "$share/dbus-1/services/$service"
service=org.freedesktop.impl.portal.desktop.nodalix.appearance.service
install -Dm644 "$data/portal/$service" "$share/dbus-1/services/$service"
install -Dm644 "$data/portal/xdg-desktop-portal-wlr.conf" "$root/etc/xdg/xdg-desktop-portal-wlr/Nodalix"

# Reuse distro defaults from the compatibility image. Only the desktop data
# schemas are installed here. Shell, Mutter and keybindings are unrelated.
schemas=$share/glib-2.0/schemas
install -d "$schemas"
install -Dm644 "$data/os.nodalix.dock.gschema.xml" "$schemas/os.nodalix.dock.gschema.xml"
install -Dm644 "$data/os.nodalix.appearance.gschema.xml" "$schemas/os.nodalix.appearance.gschema.xml"
defaults=$schemas/30-nodalix-native.gschema.override
awk '/^\[/ { keep=($0 ~ /^\[org\.gnome\.desktop\.(background|screensaver|interface)\]$/) }
     keep && !/^enable-hot-corners=/' "$here/../gnome/session/90-nodalix.gschema.override" > "$defaults"
grep -q "^icon-theme='Nodalix-Icons'$" "$defaults"
grep -q '^picture-uri-dark=.*nodalix-pliegue.jpg' "$defaults"

# A distinct session name leaves the existing login route intact.
install -Dm644 "$data/nodalix-native.desktop" "$share/wayland-sessions/nodalix-native.desktop"
