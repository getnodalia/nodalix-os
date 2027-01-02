#!/usr/bin/python3 -I
# SPDX-License-Identifier: GPL-3.0-or-later
"""One-way observations only. No inputs from the host."""
from pathlib import Path
import pwd
import subprocess
import time

marina = pwd.getpwnam("marina")
greeter = pwd.getpwnam("nodalix-greeter")
uid = marina.pw_uid
runtime = f"/run/user/{uid}"
prefix = Path("/usr/lib/nodalix/shell")


def output(*args, **kwargs):
    try:
        return subprocess.run(args, text=True, capture_output=True, timeout=3,
                              **kwargs).stdout.strip()
    except (OSError, subprocess.TimeoutExpired):
        return ""


def active():
    for line in output("loginctl", "list-sessions", "--no-legend", "--no-pager").splitlines():
        if not line.split():
            continue
        sid = line.split()[0]
        if sid.isalnum():
            data = output("loginctl", "show-session", sid, "-p", "Service", "-p", "User",
                          "-p", "Class", "-p", "Seat", "-p", "Active").splitlines()
            if {"User=" + str(uid), "Class=user", "Service=greetd", "Seat=seat0", "Active=yes"} <= set(data):
                return True
    return False


def scope():
    return output("/usr/bin/dconf", "read", "/os/nodalix/shell/active-dock",
                  env={"HOME": marina.pw_dir, "XDG_RUNTIME_DIR": runtime,
                       "DBUS_SESSION_BUS_ADDRESS": "unix:path=" + runtime + "/bus"},
                  user=uid, group=marina.pw_gid, extra_groups=[])


if output("pacman", "-Qq", "gdm") or Path("/usr/bin/gdm").exists():
    raise RuntimeError("Unexpected GDM")
print("SEAT NO_GDM", flush=True)
last = None
cycles = 0
seen = set()
while True:
    state = set()
    for proc in Path("/proc").glob("[0-9]*"):
        try:
            path = (proc / "exe").readlink()
            owner = proc.stat().st_uid
            if path.name in ("gdm", "gdm-session-worker", "gnome-shell"):
                print("SEAT FOREIGN", flush=True)
                raise SystemExit(1)
            if path == prefix / "nodalix-login" and owner == greeter.pw_uid:
                state.add("GREETER")
            if path.name == "sway" and owner == greeter.pw_uid:
                state.add("SWAY")
            if path.name == "greetd" and owner == 0:
                state.add("BROKER")
            if owner == uid:
                if path == prefix / "nodalix-compositor" and b"--session" in (proc/"cmdline").read_bytes().split(b"\0"):
                    state.add("NATIVE")
                    if b"PATH=/usr/local/sbin:/usr/local/bin:/usr/bin" in (proc/"environ").read_bytes().split(b"\0"):
                        state.add("SYSTEM_PATH")
                if path == prefix / "nodalix-panel":
                    args = (proc/"cmdline").read_bytes().split(b"\0")
                    state.add("EDITOR" if b"--spaces" in args else "WIDGETS" if b"--widgets" in args else "PANEL")
                if path == prefix / "nodalix-lock":
                    state.add("LOCK")
                if path == prefix / "nodalix-dock":
                    state.add("DOCK")
                if path.name == "nodalix-terminal":
                    state.add("TERMINAL")
        except OSError:
            continue
    if "NATIVE" in state and active():
        state.add("PAM")
        selected = scope()
        if selected in ("4", "5"):
            state.add("MODE" + selected)
    if state != last or cycles % 12 == 0:
        print("SEAT STATE", *sorted(state), flush=True)
    if cycles % 15 == 8:
        unit = "nodalix-native-seat.service"
        print("SEAT STATUS", output("systemctl", "is-active", unit), flush=True)
        filters = ("error", "failed", "denied", "invalid", "not found", "no válido", "missing",
                   "no such", "traceback", "unable", "could not", "panic", "exited", "cannot")
        for fields in (("-t", "seat-graphics"), ("-u", unit), ("_UID=" + str(uid),)):
            for line in output("journalctl", "--no-pager", "-b", "-o", "cat",
                               *fields, "-n", "75").splitlines():
                if line not in seen and (fields[0] == "-t" or any(k in line.lower() for k in filters)):
                    seen.add(line)
                    print("SEAT DIAG", line[:240], flush=True)
        if "NATIVE" in state and "PAM" not in state:
            print("SEAT SESSIONS", output("loginctl", "list-sessions", "--no-legend",
                                          "--no-pager").replace("\n", " / "), flush=True)
    cycles += 1
    last = state
    time.sleep(.65)
