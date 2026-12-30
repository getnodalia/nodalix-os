#!/usr/bin/env bash
# Build the independent Arch preview package. Never install it or change the ISO.
set -euo pipefail
cd "$(dirname "$0")/.."
commit=$(git rev-parse --verify HEAD)
output="$PWD/dist/native-session/${commit:0:12}"
case ${1:-} in
    --prepare-only) prepare=1 ;;
    '') prepare=0 ;;
    *) echo "Usage: bash tools/build-nodalix-session.sh [--prepare-only]" >&2; exit 2 ;;
esac
mkdir -p "$output"
archive="$output/nodalix-session-preview-0.8.0.tar.zst"
# The calculator library inherits its version and MSRV from the apps workspace.
# Include the complete manifests to keep Cargo's membership resolution intact.
git archive --format=tar "$commit" -- compositor apps \
    packaging/nodalix-wallpapers/nodalix-pliegue.jpg \
    gnome/session/90-nodalix.gschema.override | zstd -q -f -o "$archive"
digest=$(sha256sum "$archive" | cut -d' ' -f1)
git show "$commit:compositor/packaging/PKGBUILD" | sed "s/@SOURCE_SHA256@/$digest/" > "$output/PKGBUILD"
echo "Prepared $commit in $output"
if (( ! prepare )); then
    cd "$output"
    makepkg --cleanbuild --clean
fi
