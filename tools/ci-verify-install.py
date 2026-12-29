"""Verify the installed candidate inside a disposable Arch root, before QEMU."""
import argparse
import os
from pathlib import Path
import subprocess

REPOSITORY_KEY = "3DE029728CDE1828E18B437930D356AC0F6AB1CF"
LEGACY_PATHS = (
    "usr/share/wayland-sessions/hyprland.desktop",
    "etc/xdg/quickshell",
    "etc/greetd",
    "etc/xdg/nodalix/hyprland.lua",
    "etc/skel/.config/hypr",
    "home/migration-test/.config/hypr",
)


def verify_repository_key(listing):
    # GnuPG's colon listing gives validity on pub, followed by its fingerprint.
    # A subkey fingerprint or a key with ownertrust alone is insufficient.
    primary = False
    for line in listing.splitlines():
        fields = line.split(":")
        if fields[0] == "pub":
            primary = len(fields) > 1 and fields[1] in ("f", "u")
        elif fields[0] in ("sub", "fpr"):
            if primary and fields[0] == "fpr" and len(fields) > 9 and fields[9] == REPOSITORY_KEY:
                return
            primary = False
    raise RuntimeError("The installed Nodalix repository key is missing or not fully valid")


def verify_migration(root, packages):
    for package in packages:
        if package.startswith(("hypr", "quickshell", "greetd")) or package in {
            "nodalix-shell", "nodalix-greeter-theme", "nodalix-hymission",
            "nodalix-wallpaper-engine", "xdg-desktop-portal-hyprland",
        }:
            raise RuntimeError(f"Legacy desktop package remains installed: {package}")
    for relative in LEGACY_PATHS:
        path = root / relative
        if path.exists() or path.is_symlink():
            raise RuntimeError(f"Legacy desktop path remains after migration: {path}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("clean", "migrated"))
    args = parser.parse_args()
    if os.environ.get("NODALIX_CI_CONTAINER") != "1":
        parser.error("Disposable CI container required")
    home = subprocess.check_output(["pacman-conf", "GPGDir"], text=True).strip()
    if not Path(home).is_absolute():
        raise RuntimeError("Missing pacman GPGDir")
    listing = subprocess.check_output([
        "gpg", "--no-options", "--homedir", home, "--batch", "--with-colons",
        "--list-keys", REPOSITORY_KEY,
    ], text=True)
    verify_repository_key(listing)
    if args.mode == "migrated":
        packages = subprocess.check_output(["pacman", "-Qq"], text=True).splitlines()
        verify_migration(Path("/"), packages)
        print("Legacy desktop packages and configuration absent after migration")
    print("Nodalix repository key verified in the installed pacman keyring")


if __name__ == "__main__":
    main()
