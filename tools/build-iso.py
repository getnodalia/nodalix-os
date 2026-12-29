#!/usr/bin/env python3
"""Build the installable Nodalix OS ISO from verified release packages."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import stat
import re
import shutil
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SESSION_PARTS = (
    "compositor", "panel", "dock", "launcher", "quick", "lock", "polkit",
    "capture", "clock", "notifications", "idle", "osd",
)


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def iso_label(version: str) -> str:
    # 0.2.1 -> NODALIX_021
    token = version.replace(".", "").replace("-", "_").upper()
    token = re.sub(r"[^A-Z0-9_]", "_", token)
    return f"NODALIX_{token}"[:32]


def safe_package_filename(package: str, name: str) -> bool:
    if Path(name).name != name:
        return False
    if package == "linux-nodalix":
        return re.fullmatch(
            r"linux-nodalix-[0-9]+\.[0-9]+\.[0-9]+-[0-9]+(?:\.[0-9]+)?-x86_64\.pkg\.tar\.zst",
            name,
        ) is not None
    return name.startswith(("nodalix-", "gnome-rounded-blur-"))


def release_identity(version: str) -> str:
    """The /etc/nodalix-release that the nodalix-release package installs.

    The live root does not install that package, because it depends on every
    release component, so the ISO writes the same file itself. Without it the
    live session's Updates page reports the version as "No disponible".
    """
    channel = "beta" if "-beta." in version or "-rc." in version else "stable"
    return (
        f'NAME="Nodalix"\nVERSION="{version}"\n'
        f'VERSION_ID="{version}"\nCHANNEL="{channel}"\n'
    )


def brand_boot_configs(profile: Path, version: str) -> None:
    profile_root = profile.resolve()
    for directory in (
        "syslinux",
        "efiboot",
        "grub",
    ):
        target = profile / directory

        if target.is_symlink() or not target.is_dir():
            continue

        for path in target.rglob("*"):
            if path.suffix not in {".cfg", ".conf"} or path.is_symlink() or not path.is_file():
                continue
            if not path.resolve().is_relative_to(profile_root):
                continue
            fd = os.open(path, os.O_RDWR | os.O_NOFOLLOW | os.O_NONBLOCK)
            with os.fdopen(fd, "r+", encoding="utf-8") as stream:
                if not stat.S_ISREG(os.fstat(stream.fileno()).st_mode):
                    continue
                text = stream.read().replace("Arch Linux", f"Nodalix OS {version}")
                stream.seek(0)
                stream.write(text)
                stream.truncate()



def prepare(assets: Path, work: Path) -> tuple[Path, str]:
    if work.exists():
        raise ValueError(
            "Choose a new work directory; existing ISO builds are never erased"
        )

    version = (ROOT / "VERSION").read_text(encoding="utf-8").strip()

    manifest_path = assets / "nodalix-manifest.json"
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))

    if manifest["version"] != version:
        raise ValueError(
            f"Manifest version {manifest['version']} does not match VERSION {version}"
        )

    if manifest["channel"] != "stable":
        raise ValueError("Installable ISO images are built only from stable releases")

    packages: list[Path] = []

    for entry in manifest["components"]:
        if not entry.get("required", False):
            continue
        name = entry["asset"]

        if not safe_package_filename(entry.get("package", ""), name):
            raise ValueError(f"Unsafe package filename: {name}")

        package = assets / name

        if not package.is_file():
            raise ValueError(f"Missing release package: {name}")

        if package.stat().st_size != entry["size"]:
            raise ValueError(f"Invalid package size: {name}")

        if sha256(package) != entry["sha256"]:
            raise ValueError(f"Invalid package checksum: {name}")

        packages.append(package)

    profile = work / "profile"

    shutil.copytree(
        "/usr/share/archiso/configs/releng",
        profile,
        symlinks=True,
    )

    root = profile / "airootfs"

    payload = root / "usr/share/nodalix-installer"

    shutil.copytree(
        ROOT / "iso/installer",
        payload,
        ignore=shutil.ignore_patterns("__pycache__"),
    )

    shutil.copytree(
        ROOT / "iso/overlay",
        payload / "overlay",
    )

    shutil.copytree(
        ROOT / "iso/overlay",
        root,
        dirs_exist_ok=True,
    )

    # nodalix-wallpapers owns the live wallpaper; do not pre-copy it into airootfs.

    # The installer and Archinstall profile use this instead of hardcoded
    # version numbers.
    shutil.copy2(
        ROOT / "VERSION",
        payload / "VERSION",
    )

    package_dir = payload / "packages"
    package_dir.mkdir()

    for package in packages:
        shutil.copy2(
            package,
            package_dir / package.name,
        )

    shutil.copy2(
        manifest_path,
        package_dir / "nodalix-manifest.json",
    )

    subprocess.run(
        [
            "repo-add",
            str(package_dir / "nodalix.db.tar.gz"),
            *map(str, sorted(package_dir.glob("*.pkg.tar.zst"))),
        ],
        check=True,
    )

    with (profile / "pacman.conf").open("a", encoding="utf-8") as stream:
        stream.write(
            "\n"
            "[nodalix]\n"
            "SigLevel = Never\n"
            f"Server = file://{package_dir}\n"
        )

    base = (
        "base linux linux-firmware amd-ucode intel-ucode "
        "arch-install-scripts archinstall "
        "mkinitcpio mkinitcpio-archiso mkinitcpio-nfs-utils "
        "nbd syslinux edk2-shell memtest86+ memtest86+-efi "
        "dosfstools e2fsprogs btrfs-progs xfsprogs "
        "cryptsetup lvm2 parted gptfdisk efibootmgr grub "
        "nano zsh grml-zsh-config openssh pciutils usbutils "
        "iw iwd wireless-regdb wget curl git rsync "
        "squashfs-tools less man-db dialog alsa-utils"
    ).split()

    desktop = (ROOT / "iso/installer/packages.txt").read_text(
        encoding="utf-8"
    ).split()

    # Keep the live medium below GitHub's release-asset limits without
    # trimming hardware firmware.
    desktop = [
        package
        for package in desktop
        if (not package.startswith("nodalix-") or package in {"nodalix-ajustes", "nodalix-monitor", "nodalix-archivador", "nodalix-terminal", "nodalix-vista", "nodalix-calculator", "nodalix-editor", "nodalix-screenshot", "nodalix-calendar", "nodalix-reminders", "nodalix-notes", "nodalix-weather", "nodalix-maps", "nodalix-brujula", "nodalix-settings", "nodalix-video-wallpapers"}) and package not in {
            "noto-fonts",
            "noto-fonts-cjk",
            "noto-fonts-emoji",
            "ttf-liberation",
            "ttf-carlito",
            "ttf-caladea",
            "firefox",
            "gcc",
        }
    ]

    base += [
        "python-systemd", "seatd", "libinput", "libxkbcommon", "wayland", "libglvnd",
        "xdg-desktop-portal-wlr", "polkit", "dconf", "gsettings-desktop-schemas",
        # gresource: the live verification reads the module registry built
        # into the Shell library.
        "glib2-devel",
        "timeshift",
    ]

    # Only install components required by the live desktop itself.
    #
    # Every release package is still stored under
    # /usr/share/nodalix-installer/packages and is installed into the
    # target system by the installer. Installing all of them into the
    # live root as well duplicates large assets such as wallpapers and
    # large font collections and can push the ISO over GitHub Releases 2 GiB limit.
    live_nodalix_packages = [
        "nodalix-gnome",
        "nodalix-gnome-shell",
        "nodalix-settings",
        "nodalix-ajustes",
        "nodalix-monitor",
        "nodalix-archivador",
        "nodalix-terminal",
        "nodalix-vista",
        "nodalix-calculator",
        "nodalix-editor",
        "nodalix-screenshot",
        "nodalix-calendar",
        "nodalix-reminders",
        "nodalix-notes",
        "nodalix-weather",
        "nodalix-maps",
        "nodalix-brujula",
        "nodalix-video-wallpapers",
        "nodalix-integrations",
        "nodalix-wallpapers",
        "nodalix-cursor-theme",
        "nodalix-emoji",
        "nodalix-fonts",
        "nodalix-colloid-icons",
        "nodalix-phone-link",
        "nodalix-ofono",
        "gnome-rounded-blur",
    ]

    (profile / "packages.x86_64").write_text(
        "\n".join(
            sorted(
                set(
                    base
                    + desktop
                    + live_nodalix_packages
                )
            )
        )
        + "\n",
        encoding="utf-8",
    )

    definition_path = profile / "profiledef.sh"
    definition = definition_path.read_text(encoding="utf-8")

    definition += f"""
iso_name="nodalix"
iso_label="{iso_label(version)}"
iso_publisher="Nodalix OS"
iso_application="Nodalix OS Live and Installer"
iso_version="{version}"
file_permissions+=(
 ["/usr/local/bin/nodalix-session"]="0:0:755"
 ["/usr/local/bin/nodalix-install"]="0:0:755"
 ["/usr/local/bin/nodalix-live-setup"]="0:0:755"
 ["/usr/share/nodalix-installer/overlay/usr/local/bin/nodalix-session"]="0:0:755"
 ["/etc/sudoers.d/nodalix-live"]="0:0:440"
)
"""

    definition_path.write_text(
        definition,
        encoding="utf-8",
    )

    shutil.copy2(
        ROOT / "iso/installer/nodalix-install",
        root / "usr/local/bin/nodalix-install",
    )

    shutil.copy2(payload / "nodalix-live-setup", root / "usr/local/bin/nodalix-live-setup")
    shutil.copy2(payload / "nodalix-live.service", root / "etc/systemd/system/nodalix-live.service")

    # Remove remote automation and SSH access inherited from Arch's rescue ISO.
    for directory in ("etc/systemd/system",):
        for path in (root / directory).rglob("*"):
            if (
                path.is_symlink()
                and any(
                    token in path.name
                    for token in (
                        "sshd",
                        "cloud-",
                        "networkd",
                        "iwd",
                        "ModemManager",
                        "vbox",
                        "vmware",
                        "vmtools",
                        "livecd-talk",
                    )
                )
            ):
                path.unlink()

    (root / "root/.automated_script.sh").unlink(
        missing_ok=True
    )

    (root / "root/.zlogin").write_text(
        "",
        encoding="utf-8",
    )

    getty = root / "etc/systemd/system/getty@tty1.service.d"

    if getty.exists():
        for path in getty.glob("*"):
            path.unlink()

    custom = root / "root/customize_airootfs.sh"

    custom.write_text(
        """#!/bin/bash
set -euo pipefail

useradd -m -G wheel,audio,video -s /bin/bash nodalix
passwd -d nodalix


install -d /etc/dconf/db/local.d /etc/dconf/profile
printf 'user-db:user\\n system-db:local\\n' | sed 's/^ //' > /etc/dconf/profile/user
printf '[org/gnome/desktop/session]\\nidle-delay=uint32 0\\n[org/gnome/desktop/screensaver]\\nlock-enabled=false\\n' > /etc/dconf/db/local.d/00-live
# Live defaults have to survive the extra schemas installed by archiso.
# The writable per-user database stays first in the profile.
cat > /etc/dconf/db/local.d/10-nodalix-wallpaper <<'WALLPAPER'
[org/gnome/desktop/background]
picture-uri='file:///usr/share/backgrounds/nodalix/static/nodalix-pliegue.jpg'
picture-uri-dark='file:///usr/share/backgrounds/nodalix/static/nodalix-pliegue.jpg'
[org/gnome/desktop/screensaver]
picture-uri='file:///usr/share/backgrounds/nodalix/static/nodalix-pliegue.jpg'
WALLPAPER
dconf update
# Seed only this disposable live account. Give the first-login migration
# an explicit still image, even if a legacy wallpaper preference is in skel.
install -d -m700 /home/nodalix/.config/dconf
live_seed=$(mktemp -d)
cp /etc/dconf/db/local.d/10-nodalix-wallpaper "$live_seed/"
dconf compile /home/nodalix/.config/dconf/user "$live_seed"
rm -f "$live_seed/10-nodalix-wallpaper"
rmdir "$live_seed"
chown -R nodalix:nodalix /home/nodalix

# Documentation and package caches are unnecessary on the ephemeral live
# session and only increase the release asset size.
rm -rf \
    /usr/share/doc/* \
    /usr/share/man/* \
    /usr/share/info/* \
    /var/cache/pacman/pkg/*

systemctl disable gdm.service
systemctl set-default graphical.target
systemctl enable \
    NetworkManager \
    bluetooth \
    cups.socket \
    nodalix-live.service \
    power-profiles-daemon

systemctl disable \
    systemd-networkd \
    systemd-networkd-wait-online \
    iwd \
    sshd \
    nodalix-icloud-drive.service \
    nodalix-icloud-sync.timer 2>/dev/null || true

printf 'en_US.UTF-8 UTF-8\\nes_ES.UTF-8 UTF-8\\n' > /etc/locale.gen
locale-gen
printf 'LANG=es_ES.UTF-8\\n' > /etc/locale.conf
""",
        encoding="utf-8",
    )

    (root / "etc").mkdir(parents=True, exist_ok=True)
    (root / "etc/nodalix-release").write_text(
        release_identity(version), encoding="utf-8"
    )

    sudoers = root / "etc/sudoers.d/nodalix-live"
    sudoers.parent.mkdir(
        parents=True,
        exist_ok=True,
    )

    sudoers.write_text(
        "nodalix ALL=(root) NOPASSWD: /usr/local/bin/nodalix-install \"\", /usr/local/bin/nodalix-install --nodui\n",
        encoding="utf-8",
    )

    gdm_config = root / "etc/gdm/custom.conf"
    gdm_config.parent.mkdir(parents=True, exist_ok=True)
    gdm_config.write_text("[daemon]\nWaylandEnable=true\nAutomaticLoginEnable=true\nAutomaticLogin=nodalix\n", encoding="utf-8")

    applications = root / "usr/share/applications"
    applications.mkdir(
        parents=True,
        exist_ok=True,
    )

    (applications / "nodalix-install.desktop").write_text(
        "[Desktop Entry]\n"
        "Type=Application\n"
        "Name=Install Nodalix\n"
        "Name[es]=Instalar Nodalix\n"
        "Exec=nodalix-settings --install\n"
        "Icon=system-software-install\n"
        "Categories=System;\n"
        "Actions=Terminal;\n"
        "\n[Desktop Action Terminal]\n"
        "Name=Open the terminal installer\n"
        "Name[es]=Abrir el instalador en Terminal\n"
        "Exec=nodalix-terminal --title=Install-Nodalix -- sudo /usr/local/bin/nodalix-install\n",
        encoding="utf-8",
    )

    # The native compositor already starts setup. Do not start it a second
    # time via XDG autostart, including on an explicit desktop-only boot.
    autostart = root / "etc/xdg/autostart"
    autostart.mkdir(parents=True, exist_ok=True)
    (autostart / "nodalix-install.desktop").write_text(
        "[Desktop Entry]\nType=Application\nName=Nodalix\n"
        "OnlyShowIn=GNOME;\nTryExec=nodalix-settings\nExec=/usr/local/bin/nodalix-live-setup\n",
        encoding="utf-8",
    )

    brand_boot_configs(profile, version)

    return profile, version


def stage_native_session(profile: Path, stage: Path) -> None:
    """Keep the live and installed copies identical without copying the live home."""
    root = profile / "airootfs"
    shell = stage / "usr/lib/nodalix/shell"
    for part in SESSION_PARTS:
        binary = shell / f"nodalix-{part}"
        if not binary.is_file() or not os.access(binary, os.X_OK):
            raise ValueError(f"Incomplete native session: {part}")
    records = {}
    for source in sorted(stage.rglob("*")):
        if source.is_symlink():
            raise ValueError("Unexpected symlink in the native session")
        if not source.is_file():
            continue
        name = source.relative_to(stage)
        if name.parts[0] not in {"usr", "etc"}:
            raise ValueError("Unexpected native session path")
        target = root / name
        target.parent.mkdir(parents=True, exist_ok=True)
        if target.exists() or target.is_symlink():
            raise ValueError(f"Native session path already taken: {name}")
        shutil.copy2(source, target)
        records[str(name)] = sha256(target)
    manifest = root / "usr/share/nodalix-installer/native-session.json"
    manifest.write_text(json.dumps(records, sort_keys=True), encoding="utf-8")

    # mkarchiso copies airootfs with --no-preserve=ownership,mode. copy2's
    # execute bits alone never reach the live user or the installed system.
    # Only emit fixed executable names, never paths supplied by the stage.
    with (profile / "profiledef.sh").open("a", encoding="utf-8") as definition:
        definition.write("\nfile_permissions+=(\n")
        for part in SESSION_PARTS:
            definition.write(f' ["/usr/lib/nodalix/shell/nodalix-{part}"]="0:0:755"\n')
        definition.write(")\n")


def main() -> None:
    parser = argparse.ArgumentParser()

    parser.add_argument(
        "--assets",
        type=Path,
        required=True,
    )

    parser.add_argument(
        "--work",
        type=Path,
        required=True,
    )

    parser.add_argument(
        "--output",
        type=Path,
        required=True,
    )

    parser.add_argument(
        "--prepare-only",
        action="store_true",
    )

    args = parser.parse_args()

    assets = args.assets.resolve()
    work = args.work.resolve()
    output = args.output.resolve()

    output.mkdir(
        parents=True,
        exist_ok=True,
    )

    profile, version = prepare(
        assets,
        work,
    )

    if args.prepare_only:
        print(profile)
        return

    stage = work / "native-session"
    subprocess.run(["bash", str(ROOT / "tools/compile-live-session.sh"), str(stage)], check=True)
    stage_native_session(profile, stage)

    subprocess.run(
        [
            "mkarchiso",
            "-v",
            "-w",
            str(work / "build"),
            "-o",
            str(output),
            str(profile),
        ],
        check=True,
    )

    expected = output / f"nodalix-{version}-x86_64.iso"

    if not expected.is_file():
        images = sorted(
            output.glob("nodalix-*.iso")
        )

        raise RuntimeError(
            "Expected ISO "
            f"{expected.name}; generated: "
            + ", ".join(
                image.name
                for image in images
            )
        )

    checksum = sha256(expected)

    checksum_path = expected.with_suffix(
        ".iso.sha256"
    )

    checksum_path.write_text(
        f"{checksum}  {expected.name}\n",
        encoding="utf-8",
    )

    print(expected)
    print(checksum_path)


if __name__ == "__main__":
    main()
