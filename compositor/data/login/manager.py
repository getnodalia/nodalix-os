# SPDX-License-Identifier: GPL-3.0-or-later
"""Validate a trial seat and select the display manager for the next boot."""
import argparse
import os
from pathlib import Path
import stat
import subprocess
import tempfile

UNITS = Path("/usr/lib/systemd/system")
GDM = UNITS / "gdm.service"
LOGIN = UNITS / "nodalix-login.service"
ONCE = UNITS / "nodalix-login-once.service"
ALIAS = Path("/etc/systemd/system/display-manager.service")
DATA = Path("/usr/lib/nodalix/login")
COMMANDS = (
    "/usr/lib/nodalix/login/greetd", "/usr/lib/nodalix/login/start-greeter", "/usr/bin/sway", "/usr/bin/swaymsg",
    "/usr/lib/nodalix/shell/nodalix-login", "/usr/lib/nodalix/shell/nodalix-compositor",
    "/usr/lib/nodalix/nodalix-gnome-session",
)


def system_file(path, executable=False):
    info = path.lstat()
    if (not stat.S_ISREG(info.st_mode) or info.st_uid != 0
            or info.st_mode & (stat.S_IWGRP | stat.S_IWOTH)
            or (executable and not os.access(path, os.X_OK))):
        raise ValueError(f"Archivo de sistema no válido: {path}")


def pam_rules():
    admin = Path("/etc/pam.d/greetd")
    if admin.exists() or admin.is_symlink():
        return admin
    return Path("/usr/lib/pam.d/greetd")


def check():
    if Path("/run/archiso").exists():
        raise ValueError("El acceso de prueba requiere una instalación en disco")
    for path in (GDM, LOGIN, ONCE, UNITS / "nodalix-login-trial.target", DATA / "manager.py", DATA / "greetd.toml", DATA / "sway.conf",
                 pam_rules(),
                 Path("/var/lib/nodalix-updater/migrations/gnome-0.3.0/completed.json")):
        system_file(path)
    for name in COMMANDS:
        system_file(Path(name), executable=True)
    greeter_account()


def native_check():
    """Only for an independently provisioned seat without a display manager."""
    if Path("/run/archiso").exists() or GDM.exists():
        raise ValueError("Se necesita una instalación nativa sin GDM")
    pam = pam_rules()
    for item in (DATA / "greetd.toml", DATA / "sway.conf", DATA / "manager.py",
                 UNITS / "nodalix-native-seat.service", pam):
        system_file(item)
    for command in COMMANDS:
        if command != "/usr/lib/nodalix/nodalix-gnome-session":
            system_file(Path(command), executable=True)
    greeter_account()


def greeter_account():
    records = [row.split(":") for row in Path("/etc/passwd").read_text().splitlines()
               if row.startswith("nodalix-greeter:")]
    if (len(records) != 1 or len(records[0]) != 7 or not 0 < int(records[0][2]) < 1000
            or int(records[0][3]) == 0):
        raise ValueError("Falta la cuenta de sistema nodalix-greeter sin privilegios")


def trial_session():
    # The boot target alone is insufficient. Verify a real, local user session
    # established by greetd on the primary seat before offering persistence.
    subprocess.run(["/usr/bin/systemctl", "is-active", "--quiet",
                    "nodalix-login-trial.target"], check=True)
    subprocess.run(["/usr/bin/systemctl", "is-active", "--quiet",
                    "nodalix-login.service"], check=True)
    rows = subprocess.check_output(
        ["/usr/bin/loginctl", "list-sessions", "--no-legend", "--no-pager"], text=True
    )
    for row in rows.splitlines():
        if not row.strip():
            continue
        session = row.split()[0]
        if not session.isalnum():
            continue
        fields = subprocess.check_output(
            ["/usr/bin/loginctl", "show-session", session, "--no-pager",
             "-p", "Service", "-p", "Class", "-p", "Seat", "-p", "Active", "-p", "User"],
            text=True,
        ).splitlines()
        values = dict(line.split("=", 1) for line in fields if "=" in line)
        if (values.get("Service") == "greetd" and values.get("Class") == "user"
                and values.get("Seat") == "seat0" and values.get("Active") == "yes"
                and 1000 <= int(values.get("User", 0)) < 65534):
            return
    raise ValueError("Inicia sesión con Nodalix Login en el arranque de prueba")


def select(destination, *, consume=False):
    if destination not in (GDM, LOGIN, ONCE):
        raise ValueError("Gestor no válido")
    if os.geteuid() != 0:
        raise PermissionError("Se necesita administración para cambiar el gestor")
    system_file(GDM)
    current = ALIAS.readlink()
    if current not in (GDM, LOGIN, ONCE):
        raise ValueError("Se conserva la configuración personalizada de acceso")
    if consume and (current != ONCE or destination != GDM):
        raise ValueError("No hay una prueba de arranque pendiente")
    if destination == current:
        return
    if destination == ONCE:
        if current != GDM:
            raise ValueError("La prueba requiere GDM como gestor de recuperación")
        check()
    if destination == LOGIN:
        check()
        trial_session()
    # Do not stop, restart, or reload a running session. An interrupted write
    # leaves the old link or the complete new link. Never expose a missing alias.
    with tempfile.TemporaryDirectory(dir=ALIAS.parent) as tmp:
        pending = Path(tmp) / ALIAS.name
        pending.symlink_to(destination)
        if ALIAS.readlink() != current:
            raise ValueError("El gestor cambió durante la operación")
        os.replace(pending, ALIAS)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("operation", choices=("check", "check-native", "trial", "consume", "select", "restore"))
    action = parser.parse_args().operation
    try:
        if action in ("check", "check-native"):
            if action == "check-native":
                native_check()
            else:
                check()
            print("Requisitos de Nodalix Login disponibles")
        else:
            destination = {"select": LOGIN, "trial": ONCE}.get(action, GDM)
            select(destination, consume=action == "consume")
            # Keep explicit recovery across reboots. Consuming a one-boot
            # trial also returns to GDM, as on previous releases.
            recovery = Path("/etc/nodalix/use-gdm")
            if action in ("restore", "consume"):
                recovery.parent.mkdir(mode=0o755, exist_ok=True)
                recovery.touch(exist_ok=True)
            elif action == "select":
                recovery.unlink(missing_ok=True)
            print(f"Próximo arranque: {ALIAS.readlink().name}")
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"No se ha cambiado el gestor de acceso. {error}\n")


if __name__ == "__main__":
    main()
