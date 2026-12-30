#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Adds Nodalix's own shell as one more session of the login screen, from a build of this
# folder. The other sessions are left as they are.
#
#   cargo build --release
#   sudo ./install.sh
#   sudo ./install.sh --remove
set -eu

here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
built=${BUILT:-$here/target/release}
root=${DESTDIR:-}
shell=usr/lib/nodalix/shell

programs="nodalix-compositor nodalix-capture nodalix-clock nodalix-dock nodalix-idle
nodalix-launcher nodalix-lock nodalix-menu nodalix-notifications nodalix-osd nodalix-panel
nodalix-polkit
nodalix-quick"

# Each line: the file here, where it goes and its mode.
files="data/session/nodalix-session $shell/nodalix-session 755
data/session/nodalix-next.desktop usr/share/wayland-sessions/nodalix-next.desktop 644
data/session/nodalix-next-session.target usr/lib/systemd/user/nodalix-next-session.target 644
data/nodalix-lock.pam etc/pam.d/nodalix-lock 644
data/portal/nodalix.portal usr/share/xdg-desktop-portal/portals/nodalix.portal 644
data/portal/nodalix-portals.conf usr/share/xdg-desktop-portal/nodalix-portals.conf 644
data/portal/org.freedesktop.impl.portal.desktop.nodalix.service usr/share/dbus-1/services/org.freedesktop.impl.portal.desktop.nodalix.service 644
data/portal/xdg-desktop-portal-wlr.conf etc/xdg/xdg-desktop-portal-wlr/Nodalix 644"

case "${1:-}" in
    --remove)
        for name in $programs; do
            rm -f "$root/$shell/$name"
        done
        echo "$files" | while read -r _ target _; do
            rm -f "$root/$target"
        done
        rmdir "$root/$shell" 2>/dev/null || true
        echo "La sesión de pruebas se ha quitado."
        ;;
    "")
        for name in $programs; do
            if [ ! -f "$built/$name" ]; then
                echo "Falta $built/$name: compila antes con 'cargo build --release'." >&2
                exit 1
            fi
        done
        for name in $programs; do
            install -Dm755 "$built/$name" "$root/$shell/$name"
        done
        echo "$files" | while read -r source target mode; do
            install -Dm"$mode" "$here/$source" "$root/$target"
        done
        echo "Instalada. Elige «Nodalix (shell propia, en pruebas)» en la pantalla de inicio de sesión."
        ;;
    *)
        echo "Uso: install.sh [--remove]" >&2
        exit 2
        ;;
esac
