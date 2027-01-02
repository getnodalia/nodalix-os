#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# The container is a throwaway Arch build root. Never run on an installed OS.
set -euo pipefail
[[ ${NODALIX_SEAT_TEST:-} == 1 && -f /.dockerenv && $PWD == /src && ! -e /out/disk.raw ]] || exit 1
export LC_ALL=C
printf '%s  %s\n' '7697512a1f9e3b4875c58c65cd8b4fd57a29ee9568b89b92500a20e48490863a' dist/store/nodalix-store-0.8.0beta.4-2-x86_64.pkg.tar.zst \
  'ed836a45dbbe9e62c66a902e6fcfcc03485ff2c7a952997f9de8db4bd1794c95' dist/desktop/nodalix-session-0.8.0beta.4-2-x86_64.pkg.tar.zst | sha256sum -c -
pacman -Syu --noconfirm --needed python libarchive glibc-locales linux mkinitcpio e2fsprogs \
    base-devel git rust pkgconf glib2-devel greetd sway procps-ng dbus mesa libinput \
    wayland libxkbcommon seatd polkit dconf ttf-dejavu xkeyboard-config systemd-sysvcompat
pacman-key --init
# Use a single transaction for the native desktop, Store, NXPM, fonts and
# application packages. Resolve only the external dependencies with pacman.
python - <<'PY'
from pathlib import Path
import subprocess, re
paths = []
for name in "session settings updater apps nxpm fonts emoji colloid-icons cursor-theme wallpapers ajustes monitor archivador terminal vista editor calculator maps calendar notes reminders weather".split():
    package, = Path("dist/desktop").glob(f"nodalix-{name}-[0-9]*.pkg.tar.zst")
    paths.append(package)
paths.extend(Path("dist/store").glob("nodalix-store-[0-9]*.pkg.tar.zst"))
rows = [subprocess.check_output(["bsdtar", "-xOf", str(p), ".PKGINFO"], text=True).splitlines() for p in paths]
def field(line):
    return re.split("[<>=]", line.split(" = ", 1)[1])[0]
local = {field(s) for row in rows for s in row if s.startswith(("pkgname = ", "provides = "))}
deps = {s.split(" = ", 1)[1] for row in rows for s in row if s.startswith("depend = ") and field(s) not in local}
subprocess.run(["pacman", "-S", "--needed", "--noconfirm", *sorted(deps)], check=True)
subprocess.run(["pacman", "-U", "--noconfirm", *map(str, paths)], check=True)
PY
if pacman -Qq gdm 2>/dev/null || [[ -e /usr/bin/gdm || -e /usr/lib/systemd/system/gdm.service ]]; then
    echo "Unexpected GDM in the native-only image" >&2
    exit 1
fi
# The base packages predate the new identity. Install the same artwork as
# nodalix-settings and build all shell clients sharing the new materials.
install -Dm644 docs/images/nodalix-logo.png /usr/share/pixmaps/nodalix-logo.png
useradd -M -d /tmp/builder -s /usr/bin/nologin builder
install -d -o builder -g builder /tmp/builder
cd /src/compositor
export CARGO_TARGET_DIR=/tmp/builder/target CARGO_HOME=/tmp/builder/.cargo
export CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
export NODALIX_TEST_ICON_DATA=/usr/share
runuser -u builder -- cargo test --locked -p nodalix-shell --lib theme::tests
runuser -u builder -- cargo test --locked --bin nodalix-login --bin nodalix-dock --bin nodalix-panel --bin nodalix-lock
runuser -u builder -- cargo build --locked -p nodalix-shell --bins
for app in "$CARGO_TARGET_DIR"/debug/nodalix-*; do
    if [[ -f $app && -x $app && -f /usr/lib/nodalix/shell/${app##*/} ]]; then
        install -m755 "$app" /usr/lib/nodalix/shell/
    fi
done
install -m755 "$CARGO_TARGET_DIR"/debug/nodalix-login /usr/lib/nodalix/shell/
cd /src
install -Dm644 -t /usr/lib/nodalix/login compositor/data/login/{greetd.toml,sway.conf,manager.py}
install -Dm644 compositor/data/login/nodalix-native-seat.service /usr/lib/systemd/system/nodalix-native-seat.service
systemd-sysusers
id greeter
pacman -Ql greetd | grep -E "greetd$|pam.d/"
install -d -m755 -o greeter -g "$(id -gn greeter)" /var/lib/nodalix-welcome
usermod -d /var/lib/nodalix-welcome greeter
python3 -I /usr/lib/nodalix/login/manager.py check-native
useradd -m -s /bin/bash -c Marina marina
umask 077
python3 -c 'import secrets; print(secrets.token_hex(8))' > /out/credential
printf 'marina:%s\n' "$(cat /out/credential)" | chpasswd
umask 022
# Two real configurations for the fictional user. No credentials, weather
# data, mock applications or desktop pixels are supplied by the test.
base=/home/marina/.config/nodalix
mkdir -p "$base"
cat > "$base/spaces.json" <<'JSON'
[1,6,[[1,"Hoy",0,false],[2,"Trabajo",1,false],[3,"Juego",2,false],[4,"Estudio",1,true],[5,"Gaming",2,true]],{"0":4,"1":5},[false,false,false,false,true,"Un momento de pausa"]]
JSON
cat > "$base/widgets-4" <<'JSON'
v3 [1,false,[[],["week","focus","progress"],[]],[[0,null],[0,null],[0,null]],[{},{},{}]]
JSON
cat > "$base/widgets-5" <<'JSON'
v3 [2,false,[[],[],["usage","traffic","clocks","stopwatch"]],[[0,null],[0,null],[0,null]],[{},{},{}]]
JSON
chown -R marina:marina /home/marina/.config
runuser -u marina -- dbus-run-session -- bash -e <<'PINS'
dconf write /os/nodalix/shell/docks/mode-4 "['os.nodalix.Archivador.desktop', 'os.nodalix.Calendar.desktop', 'os.nodalix.Calculator.desktop', 'os.nodalix.Terminal.desktop']"
dconf write /os/nodalix/shell/docks/mode-5 "['os.nodalix.Monitor.desktop', 'os.nodalix.Settings.desktop']"
PINS
printf 'LANG=es_ES.UTF-8\n' > /etc/locale.conf
printf 'KEYMAP=us\n' >/etc/vconsole.conf
ln -sf /usr/lib/systemd/system/graphical.target /etc/systemd/system/default.target
ln -s /usr/lib/systemd/system/nodalix-native-seat.service /etc/systemd/system/display-manager.service
mkdir -p /etc/systemd/system/nodalix-native-seat.service.d /etc/systemd/system/multi-user.target.wants
# greetd starts a fresh PAM environment. Set the virtual GPU renderer on
# the greeter itself, and capture its stderr even while tty1 is graphical.
sed -i 's|^command = "/usr/bin/sway |command = "/usr/bin/systemd-cat -t seat-graphics /usr/bin/env LIBSEAT_BACKEND=logind WLR_RENDERER=pixman WLR_RENDERER_ALLOW_SOFTWARE=1 LIBGL_ALWAYS_SOFTWARE=1 /usr/bin/sway |' /usr/lib/nodalix/login/greetd.toml
# Virtio VGA has no hardware renderer in this test.
printf '[Service]\nEnvironment=WLR_RENDERER=pixman WLR_NO_HARDWARE_CURSORS=1 LIBGL_ALWAYS_SOFTWARE=1\n' > /etc/systemd/system/nodalix-native-seat.service.d/software.conf
install -Dm755 tools/native-seat/observe.py /usr/local/bin/seat-observer
cat > /etc/systemd/system/seat-observer.service <<'UNIT'
[Unit]
After=systemd-logind.service
[Service]
ExecStart=/usr/local/bin/seat-observer
StandardOutput=tty
TTYPath=/dev/ttyS0
StandardError=journal
UNIT
ln -s ../seat-observer.service /etc/systemd/system/multi-user.target.wants/seat-observer.service
printf 'MODULES=(virtio_pci virtio_blk virtio_gpu ext4 xhci_pci usbhid)\nHOOKS=(base systemd modconf block filesystems)\n' >/tmp/seat-init.conf
kernel=$(dirname "$(find /usr/lib/modules -name pkgbase -print -quit)")
mkinitcpio -k "${kernel##*/}" -c /tmp/seat-init.conf -g /out/initrd
cp /boot/vmlinuz-linux /out/kernel
# Only installed files enter the virtual disk. No GitHub token, host home,
# checkout, pacman download cache, VM credentials file or cargo checkout.
root=/tmp/seat-root
mkdir -p "$root"/{dev,proc,sys,run,tmp,root,var}
chmod 1777 "$root/tmp"
mkdir -p /opt
cp -a /{usr,etc,home,boot,opt} "$root/"
cp -a /var/{lib,log} "$root/var/"
mkdir -p "$root/var/"{local,spool}
mkdir -p "$root/var/cache"
ln -s ../run "$root/var/run"
for link in bin sbin lib lib64; do cp -a "/$link" "$root/"; done
systemd-firstboot --root="$root" --setup-machine-id --locale=es_ES.UTF-8 --timezone=Europe/Madrid --hostname=nodalix --force
truncate -s 14G /out/disk.raw
mkfs.ext4 -q -F -d "$root" /out/disk.raw
chown "$OWNER" /out/{kernel,initrd,disk.raw,credential}
