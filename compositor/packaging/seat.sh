#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
set -euo pipefail
dest=${1:?missing package directory}
data=$(dirname "$0")/../data/login

# Released updaters retire the old system greetd package after pacman -U.
# Use the signed Arch broker and its unmodified PAM rules privately, with
# no conflicting /usr/bin, /etc/greetd or standalone greetd.service files.
pacman -Qkk greetd
install -Dm755 "$data/start-greeter" "$dest/usr/lib/nodalix/login/start-greeter"
install -Dm755 /usr/bin/greetd "$dest/usr/lib/nodalix/login/greetd"
install -Dm644 /etc/pam.d/greetd "$dest/usr/lib/pam.d/greetd"
pacman -Q greetd > "$dest/usr/lib/nodalix/login/broker-version"
install -Dm755 "$data/generator" "$dest/usr/lib/systemd/system-generators/nodalix-login"
install -Dm644 "$data/sysusers.conf" "$dest/usr/lib/sysusers.d/nodalix-login.conf"
install -Dm644 "$data/tmpfiles.conf" "$dest/usr/lib/tmpfiles.d/nodalix-login.conf"
