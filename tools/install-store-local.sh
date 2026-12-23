#!/usr/bin/env bash
# Builds NXPM and the Store from this checkout and installs them over the installed ones, to try
# them on a real system before they are released. Nothing here is published.
#
#   tools/install-store-local.sh
#
# It asks for the sudo password to install. To go back to the released 0.7.0 ones:
#   cd /tmp
#   curl -LO https://github.com/getnodalia/nodalix-os/releases/download/0.7.0/nodalix-store-0.7.0-1-x86_64.pkg.tar.zst
#   curl -LO https://github.com/getnodalia/nodalix-os/releases/download/0.7.0/nodalix-nxpm-0.7.0-2-any.pkg.tar.zst
#   sudo pacman -U nodalix-store-0.7.0-1-x86_64.pkg.tar.zst nodalix-nxpm-0.7.0-2-any.pkg.tar.zst
set -euo pipefail
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd -P)
work=${NODALIX_LOCAL_BUILD:-$HOME/nodalix-build-store}
version_of() { sed -n "s/^$2=//p" "$root/packaging/$1/PKGBUILD"; }

echo "==> Building from $(git -C "$root" rev-parse --short HEAD) ($(git -C "$root" rev-parse --abbrev-ref HEAD))"
rm -rf "$work"
mkdir -p "$work/nodalix-nxpm" "$work/nodalix-store"
cp "$root/packaging/nodalix-nxpm/PKGBUILD" "$work/nodalix-nxpm/"
tar --zstd -C "$root" -cf "$work/nodalix-nxpm/nodalix-nxpm-$(version_of nodalix-nxpm pkgver).tar.zst" \
  --exclude='*/__pycache__' --exclude='*.pyc' --exclude='nxpm/tests' --exclude='nxpm/.pytest_cache' \
  nxpm docs/nxpm.md
cp "$root/packaging/nodalix-store/PKGBUILD" "$work/nodalix-store/"
tar --zstd -C "$root" -cf "$work/nodalix-store/nodalix-store-$(version_of nodalix-store pkgver).tar.zst" \
  --exclude='apps/target' apps nxpm/share

files=()
for name in nodalix-nxpm nodalix-store; do
  (cd "$work/$name" && makepkg -f -s --noconfirm --cleanbuild)
  arch=$([[ $name == nodalix-nxpm ]] && echo any || echo x86_64)
  files+=("$work/$name/$name-$(version_of "$name" pkgver)-$(version_of "$name" pkgrel)-$arch.pkg.tar.zst")
done

echo "==> Installing"
sudo pacman -U --noconfirm "${files[@]}"
# The running service and Store are the old ones until they end.
pkill -f 'nxpm daemon' || true
pkill -f '^/usr/bin/nodalix-store|nodalix-store-daemon' || true
echo "Open the Store from the launcher."
