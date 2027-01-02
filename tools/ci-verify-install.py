"""Verify the installed candidate inside a disposable Arch root, before QEMU."""
import argparse
import os
from pathlib import Path
import subprocess
import tempfile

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


def verify_vinilo_icons(root):
    artwork = []
    for theme in ("Nodalix-Icons", "Nodalix-Icons-Flat"):
        apps = root / "usr/share/icons" / theme / "apps/scalable"
        icon = apps / "dev.danielmiguelt.Vinilo.svg"
        if icon.is_symlink() or not icon.is_file() or not icon.stat().st_size:
            raise RuntimeError(f"Missing native Vinilo artwork in {theme}")
        if (apps / "vinilo.svg").resolve() != icon.resolve():
            raise RuntimeError(f"Invalid Vinilo alias in {theme}")
        artwork.append(icon.read_bytes())
    if artwork[0] == artwork[1]:
        raise RuntimeError("Vinilo must have distinct Cristal and Plano icons")


def verify_default_seat(root):
    subprocess.run(["/usr/bin/python3", "-I", str(root / "usr/lib/nodalix/login/manager.py"),
                    "check"], check=True)
    with tempfile.TemporaryDirectory() as output:
        selector = root / "usr/lib/systemd/system-generators/nodalix-login"
        subprocess.run([selector, output, output, output], check=True)
        if (Path(output) / "display-manager.service").readlink() != root / "usr/lib/systemd/system/nodalix-login.service":
            raise RuntimeError("The installed system did not select Nodalix Login")


def verify_native_session(root):
    # The fallback desktop boots independently. A passing GDM smoke test
    # alone cannot prove that the updater actually installed the native one.
    subprocess.run(["pacman", "-Qk", "nodalix-session"], check=True)
    shell = root / "usr/lib/nodalix/shell"
    entry = root / "usr/share/wayland-sessions/nodalix-native.desktop"
    if "Exec=/usr/lib/nodalix/shell/nodalix-compositor --session" not in entry.read_text().splitlines():
        raise RuntimeError("The native desktop does not launch the Nodalix compositor")
    helper = shell / "nodalix-appmenu"
    if helper.is_symlink() or not helper.is_file() or not os.access(helper, os.X_OK):
        raise RuntimeError(f"Missing native menu helper: {helper}")
    for tool in ("xwayland-satellite", "Xwayland", "sway", "swaymsg"):
        program = root / "usr/bin" / tool
        if not program.is_file() or not os.access(program, os.X_OK):
            raise RuntimeError(f"Missing X11 bridge or login executable: {program}")
    for part in ("compositor", "panel", "dock", "launcher", "quick", "lock", "login",
                 "polkit", "capture", "clock", "notifications", "idle", "osd"):
        binary = shell / ("nodalix-" + part)
        if binary.is_symlink() or not binary.is_file() or not os.access(binary, os.X_OK):
            raise RuntimeError(f"Missing native session executable: {binary}")
        dependencies = subprocess.check_output(["ldd", str(binary)], text=True,
                                                env=dict(os.environ, LC_ALL="C"))
        if "not found" in dependencies:
            raise RuntimeError(f"Unresolved desktop libraries: {binary}\n{dependencies}")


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
    verify_native_session(Path("/"))
    verify_default_seat(Path("/"))
    verify_vinilo_icons(Path("/"))
    print("Nodalix repository key verified in the installed pacman keyring")


if __name__ == "__main__":
    main()
