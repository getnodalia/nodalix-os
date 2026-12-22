#!/usr/bin/env bash
# Builds the native apps (apps/) from this checkout and installs them over the installed ones, so
# a change can be tried as the real apps and not through `cargo run`. It needs the build and run
# dependencies installed already (see packaging/nodalix-native-apps/PKGBUILD): nothing is pulled.
#
#   tools/install-native-apps-local.sh
#
# It asks for the sudo password once, at the install. Nothing here is published.
set -euo pipefail
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd -P)
work=${NODALIX_LOCAL_BUILD:-$HOME/nodalix-build}
version=$(sed -n 's/^pkgver=//p' "$root/packaging/nodalix-native-apps/PKGBUILD")

echo "==> Building from $(git -C "$root" rev-parse --short HEAD) ($(git -C "$root" rev-parse --abbrev-ref HEAD))"
if [[ -n $(git -C "$root" status --porcelain -- apps packaging gnome/control-center/ndl) ]]; then
  echo "    (there are uncommitted changes under apps/, they are built too)"
fi
rm -rf "$work"
mkdir -p "$work"
cp "$root/packaging/nodalix-native-apps/PKGBUILD" "$work/"
tar --zstd -C "$root" -cf "$work/nodalix-native-apps-$version.tar.zst" \
  --exclude='apps/target' --transform='s,^gnome/control-center/ndl/,ndl/,' \
  apps gnome/control-center/ndl/LICENSE
(cd "$work" && makepkg -f --noconfirm --nodeps --cleanbuild)

packages=(nodalix-ajustes nodalix-monitor nodalix-archivador nodalix-terminal nodalix-vista
  nodalix-calculator nodalix-editor nodalix-screenshot nodalix-calendar nodalix-reminders
  nodalix-notes nodalix-weather nodalix-maps)

echo "==> Closing the running apps"
# Not Terminal: this script may well be running in one.
pkill -f '^/usr/bin/nodalix-(archivador|settings|monitor|vista|calculator|editor|screenshot|calendar|reminders|notes|weather|maps)' || true

echo "==> Installing"
files=()
for name in "${packages[@]}"; do
  files+=("$work/$name-$version-1-x86_64.pkg.tar.zst")
done
sudo pacman -U --noconfirm "${files[@]}"

echo "==> Installed binaries"
ls -l --time-style=full-iso /usr/bin/nodalix-archivador /usr/bin/nodalix-settings
echo "Open Archivador again from the launcher. If it still looks like the old one, the launcher is"
echo "starting something else: run \`pgrep -af archivador\` and \`which -a nodalix-archivador nautilus\`."
