"""Nodalix extension of Archinstall; disk handling stays in Archinstall."""

from __future__ import annotations

import hashlib
import json
import re
import runpy
import shutil
import stat
import subprocess
from pathlib import Path

from archinstall.default_profiles.profile import (
    DisplayServerType,
    Profile,
    ProfileType,
)

GSETTINGS = "/usr/bin/gsettings"

PAYLOAD = Path(
    "/usr/share/nodalix-installer"
)


def expected_version(
    payload: Path = PAYLOAD,
) -> str:
    version_file = payload / "VERSION"

    if not version_file.is_file():
        raise ValueError(
            "The ISO contains no Nodalix VERSION file"
        )

    version = version_file.read_text(
        encoding="utf-8"
    ).strip()

    if not version:
        raise ValueError(
            "The ISO contains an empty Nodalix VERSION file"
        )

    return version


def sha256(path: Path) -> str:
    digest = hashlib.sha256()

    with path.open("rb") as stream:
        for chunk in iter(
            lambda: stream.read(1024 * 1024),
            b"",
        ):
            digest.update(chunk)

    return digest.hexdigest()


def verified_packages(
    payload: Path = PAYLOAD,
) -> list[Path]:
    version = expected_version(payload)

    manifest_path = (
        payload
        / "packages"
        / "nodalix-manifest.json"
    )

    manifest = json.loads(
        manifest_path.read_text(
            encoding="utf-8"
        )
    )

    policy = runpy.run_path(str(Path(__file__).with_name("release_policy.py")))
    policy["verify_release"](manifest, version)

    packages: list[Path] = []

    for item in manifest["components"]:
        if not item.get("required", False):
            continue
        name = item["asset"]

        kernel = item.get("package") == "linux-nodalix"
        allowed_prefixes = ("linux-nodalix-",) if kernel else ("nodalix-", "gnome-rounded-blur-")
        if Path(name).name != name or not name.startswith(allowed_prefixes):
            raise ValueError(
                f"Invalid package path: {name}"
            )

        path = (
            payload
            / "packages"
            / name
        )

        if not path.is_file():
            raise ValueError(
                f"ISO package is missing: {name}"
            )

        if path.stat().st_size != item["size"]:
            raise ValueError(
                f"Package size failed: {name}"
            )

        if sha256(path) != item["sha256"]:
            raise ValueError(
                f"Package checksum failed: {name}"
            )

        packages.append(path)

    if not packages:
        raise ValueError(
            "The ISO contains no Nodalix packages"
        )

    return packages


def native_files(payload: Path = PAYLOAD, root: Path = Path("/")):
    records = json.loads((payload / "native-session.json").read_text(encoding="utf-8"))
    allowed = {
        "usr/lib/systemd/system/nodalix-login.service",
        "usr/lib/systemd/system/nodalix-native-seat.service",
        "usr/lib/systemd/system/nodalix-login-once.service",
        "usr/lib/systemd/system/nodalix-login-trial.target",
        "usr/lib/nodalix/login/start-greeter",
        "usr/lib/nodalix/login/greetd",
        "usr/lib/systemd/system-generators/nodalix-login",
        "usr/lib/pam.d/greetd",
        "usr/lib/nodalix/login/broker-version",
        "usr/lib/sysusers.d/nodalix-login.conf",
        "usr/lib/tmpfiles.d/nodalix-login.conf",
        "usr/lib/nodalix/login/greetd.toml",
        "usr/lib/nodalix/login/sway.conf",
        "usr/lib/nodalix/login/manager.py",
        "usr/lib/systemd/user/nodalix-share.service", "etc/pam.d/nodalix-lock",
        "usr/share/xdg-desktop-portal/portals/nodalix-capture.portal",
        "usr/share/xdg-desktop-portal/portals/nodalix-appearance.portal",
        "usr/share/dbus-1/services/org.freedesktop.impl.portal.desktop.nodalix.appearance.service",
        "usr/share/xdg-desktop-portal/nodalix-portals.conf",
        "usr/share/dbus-1/services/org.freedesktop.impl.portal.desktop.nodalix.capture.service",
        "etc/xdg/xdg-desktop-portal-wlr/Nodalix",
        "usr/share/glib-2.0/schemas/os.nodalix.dock.gschema.xml",
        "usr/share/glib-2.0/schemas/os.nodalix.appearance.gschema.xml",
        "usr/share/glib-2.0/schemas/30-nodalix-native.gschema.override",
        "usr/share/wayland-sessions/nodalix-native.desktop",
    }
    allowed.update("usr/lib/nodalix/shell/nodalix-" + part for part in (
        "compositor", "panel", "dock", "launcher", "quick", "lock", "login", "polkit",
        "capture", "clock", "notifications", "idle", "osd", "appmenu"))
    if not isinstance(records, dict) or set(records) != allowed:
        raise ValueError("Invalid native session manifest")
    files = []
    for name, digest in records.items():
        source = root / name
        if source.is_symlink() or not source.is_file() or sha256(source) != digest:
            raise ValueError(f"Native session checksum failed: {name}")
        executable = name.startswith("usr/lib/nodalix/shell/") or name in {
            "usr/lib/nodalix/login/start-greeter",
            "usr/lib/nodalix/login/greetd",
            "usr/lib/systemd/system-generators/nodalix-login",
        }
        if executable and stat.S_IMODE(source.stat().st_mode) != 0o755:
            raise ValueError(f"Invalid native executable permissions: {name}")
        files.append((name, source))
    return files


class NodalixProfile(Profile):
    provisioned = False

    def verify_payload(self):
        verified_packages()
        native_files()

    def verify_installed_session(self, target: Path):
        """Check the final disk against the live manifest, including executable modes."""
        native_files(PAYLOAD, target)
        share = target / "usr/share"
        compiled = share / "glib-2.0/schemas/gschemas.compiled"
        if compiled.is_symlink() or not compiled.is_file():
            raise ValueError("incomplete")
        # A successful glib-compile-schemas can still omit a schema. Restrict
        # lookup to the target, with no inherited live schema or user settings.
        required = {
            "os.nodalix.dock": {"click-action", "magnify", "max-icon-size", "show-indicators", "show-labels"},
            "os.nodalix.appearance": {"app-icon-color", "app-icon-mode"},
        }
        for schema, expected in required.items():
            result = subprocess.run(
                [GSETTINGS, "list-keys", schema],
                env={"XDG_DATA_DIRS": str(share), "XDG_DATA_HOME": str(share),
                     "GSETTINGS_BACKEND": "memory", "LC_ALL": "C"},
                text=True, capture_output=True, timeout=10,
            )
            if result.returncode or not expected.issubset(result.stdout.splitlines()):
                raise ValueError("incomplete")

    def __init__(self):
        super().__init__(
            "Nodalix",
            ProfileType.DesktopEnv,
            support_gfx_driver=True,
            display_server=DisplayServerType.Wayland,
        )

    @property
    def packages(self):
        packages = (
            PAYLOAD
            / "packages.txt"
        ).read_text(
            encoding="utf-8"
        ).split()
        # GDM pulls in gnome-shell. The GNOME portal pulls in Nautilus.
        # Let nodalix-gnome request these dependencies during pacman -U,
        # when both Nodalix providers participate in the same transaction.
        deferred = {"gdm", "gnome-session", "xdg-desktop-portal-gnome"}
        runtime = ["xwayland-satellite", "xorg-xwayland", "python-gobject",
                   "seatd", "xdg-desktop-portal-wlr", "libinput", "libxkbcommon",
                   "gsettings-desktop-schemas", "wayland", "libglvnd"]
        return sorted(set(runtime) | {
            p for p in packages if p not in deferred
            and not p.startswith(("nodalix-", "gnome-rounded-blur"))
        })

    @property
    def services(self):
        return [
            "NetworkManager",
            "bluetooth",
            "power-profiles-daemon",
        ]

    def post_install(
        self,
        install_session,
    ):
        target = (
            install_session
            .target
            .resolve()
        )

        if (
            target == Path("/")
            or not (
                target
                / "etc/arch-release"
            ).exists()
        ):
            raise RuntimeError(
                "Refusing to deploy outside "
                "the installed target"
            )

        packages = verified_packages()

        cache = (
            target
            / "var/cache/nodalix-installer"
        )

        cache.mkdir(
            parents=True,
            exist_ok=True,
        )

        for package in packages:
            shutil.copy2(
                package,
                cache / package.name,
            )

        subprocess.run(
            [
                "arch-chroot",
                str(target),
                "pacman",
                "-U",
                "--noconfirm",
                *[
                    "/var/cache/nodalix-installer/"
                    + package.name
                    for package in packages
                ],
            ],
            check=True,
        )

        subprocess.run([
            "arch-chroot", str(target), "pacman", "-Q", "gdm", "gnome-session",
            "xdg-desktop-portal-gnome", "nodalix-gnome-shell", "nodalix-archivador",
        ], check=True)

        shutil.copytree(
            PAYLOAD / "overlay",
            target,
            dirs_exist_ok=True,
        )

        subprocess.run(["arch-chroot", str(target), "nodalix-gnome-migrate", "--system"], check=True)
        # Pacman now owns the desktop. Never repair a missing or altered
        # package by copying unmanaged executables over the installed system.
        for name, source in native_files():
            path = target / name
            if path.is_symlink() or not path.is_file() or sha256(path) != sha256(source):
                raise ValueError(f"Native session package mismatch: {name}")
        subprocess.run(["arch-chroot", str(target), "glib-compile-schemas",
                        "/usr/share/glib-2.0/schemas"], check=True)

        install_session.enable_service(
            self.services
            + [
                "gdm",
                "nodalix-update-check.timer",
            ]
        )

        shutil.copy2(
            PAYLOAD / "finish-hardware.py",
            cache / "finish-hardware.py",
        )

        subprocess.run(
            [
                "arch-chroot",
                str(target),
                "python3",
                "/var/cache/nodalix-installer/finish-hardware.py",
            ],
            check=True,
        )

        # The live account, autologin and sudo exception
        # never enter the installed target.
        shutil.rmtree(cache)

    def provision(
        self,
        install_session,
        users,
    ):
        for user in users:
            if not re.fullmatch(r"[a-z_][a-z0-9_-]{0,31}", user.username):
                raise ValueError("Invalid account")
            accounts = install_session.target / "var/lib/AccountsService/users"
            accounts.mkdir(parents=True, exist_ok=True, mode=0o700)
            selection = accounts / user.username
            selection.write_text("[User]\nSession=nodalix-native\nXSession=nodalix-native\n"
                                 "SessionType=wayland\n", encoding="utf-8")
            selection.chmod(0o600)
            home = (
                install_session.target
                / "home"
                / user.username
            )

            skeleton = (
                PAYLOAD
                / "overlay/etc/skel"
            )

            for source in skeleton.rglob("*"):
                destination = (
                    home
                    / source.relative_to(
                        skeleton
                    )
                )

                if (
                    source.is_file()
                    and not destination.exists()
                ):
                    destination.parent.mkdir(
                        parents=True,
                        exist_ok=True,
                    )

                    shutil.copy2(
                        source,
                        destination,
                    )

            # GNOME has no legacy Hyprland skeleton. A new user's directories
            # must exist before ownership is assigned by arch-chroot.
            for directory in ('.config', '.local'):
                (home / directory).mkdir(parents=True, exist_ok=True)

            subprocess.run(
                [
                    "arch-chroot",
                    str(
                        install_session.target
                    ),
                    "chown",
                    "-R",
                    user.username
                    + ":"
                    + user.username,
                    "/home/"
                    + user.username
                    + "/.config",
                    "/home/"
                    + user.username
                    + "/.local",
                ],
                check=True,
            )
        self.provisioned = bool(users) and (install_session.target / "etc/nodalix-release").is_file()
        self.install_session = install_session
