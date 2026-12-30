"""Private live ISO protocol. Only Archinstall owns partitioning and provisioning."""
from __future__ import annotations

import configparser
from contextlib import ExitStack
import json
import os
import pwd
from pathlib import Path
import re
import stat
import subprocess
import sys
import uuid

MIB = 1024**2
BOOT_MIB = 2048
MIN_ROOT_MIB = 32 * 1024
RESERVED = {"root", "daemon", "bin", "sys", "nobody", "nodalix", "guest", "systemd",
            "dbus", "gdm", "polkitd", "ftp", "mail", "http", "avahi", "uuidd", "git"}


def require(ok, code):
    if not ok:
        raise ValueError(code)


def parse(stream, regional):
    raw = stream.read(4097)
    require(len(raw) <= 4096 and raw.endswith(b"\n"), "request")
    fields = raw[:-1].decode("utf-8").split("\n")
    require(len(fields) == 14 and all(not any(ord(c) < 32 or ord(c) == 127 for c in f)
                                     for f in fields), "request")
    (version, language, keyboard, zone, hostname, name, size, sequence, filesystem,
     root, username, confirm, password, key) = fields
    require(version == "NODUI1", "request")
    settings = regional(["--regional", language, keyboard, zone, "--hostname", hostname])
    require(re.fullmatch(r"(?:sd[a-z]+|vd[a-z]+|xvd[a-z]+|nvme[0-9]+n[0-9]+|mmcblk[0-9]+)", name)
            and confirm == "BORRAR " + name, "confirm")
    require(all(re.fullmatch(r"[0-9]{1,20}", item) for item in (size, sequence, root)), "request")
    require(int(sequence) > 0 and filesystem in ("ext4", "btrfs"), "request")
    require(re.fullmatch(r"[a-z][a-z0-9_-]{0,30}", username) and username not in RESERVED, "account")
    require(12 <= len(password) and len(password.encode()) <= 128 and password.strip(), "account")
    require(not key or (12 <= len(key) and len(key.encode()) <= 128 and key.strip() and key != password), "encryption")
    return dict(settings=settings, name=name, size=int(size), sequence=int(sequence),
                filesystem=filesystem, root=int(root), username=username, password=password, key=key)


def inspect_tree(node, request):
    require(node["name"] == request["name"] and node["type"] == "disk"
            and node["size"] == request["size"] and node["log-sec"] in (512, 4096), "disk")
    require(not node["rm"] and node.get("tran") != "usb", "disk")
    for item in (node, *node.get("children", [])):
        require(item["ro"] is False and not any(item["mountpoints"]), "disk")
        if item is not node:
            require(item["type"] == "part" and not item.get("children"), "disk")
    return node["log-sec"]


def check_disk(request):
    name = request["name"]
    device = Path("/dev") / name
    sysblock = Path("/sys/class/block") / name
    require(stat.S_ISBLK(device.lstat().st_mode) and not (sysblock / "partition").exists(), "disk")
    require(int((sysblock / "diskseq").read_text()) == request["sequence"], "disk")
    output = subprocess.check_output(
        ["/usr/bin/lsblk", "--json", "--bytes", "--tree", "-o",
         "NAME,TYPE,SIZE,RO,RM,TRAN,LOG-SEC,MOUNTPOINTS", str(device)], timeout=12)
    disks = json.loads(output)["blockdevices"]
    require(len(disks) == 1, "disk")
    sector = inspect_tree(disks[0], request)
    for entry in (disks[0], *disks[0].get("children", [])):
        path = Path("/sys/class/block") / entry["name"] / "holders"
        require(not any(path.iterdir()), "disk")
    require(int((sysblock / "diskseq").read_text()) == request["sequence"], "disk")
    return sector


def layout(request, sector, uefi):
    """MiB-aligned, with a safety margin for the secondary GPT."""
    available = request["size"] // MIB - BOOT_MIB - 5
    root = request["root"] or available
    require(root >= MIN_ROOT_MIB and (not request["root"] or available - root >= 8192), "layout")
    require(uefi or request["size"] < 2**41, "layout")
    parts = []

    def measure(value):
        return {"value": value, "unit": "MiB", "sector_size": {"unit": "B", "value": sector}}

    def add(mount, fs, size, flags):
        start = 1 + sum(p["size"]["value"] for p in parts)
        parts.append({"status": "create", "type": "primary", "dev_path": None,
                      "obj_id": str(uuid.uuid4()), "mountpoint": mount, "flags": flags,
                      "fs_type": fs, "size": measure(size), "start": measure(start),
                      "mount_options": [], "btrfs": []})

    add("/boot", "fat32", BOOT_MIB, ["boot", "esp"] if uefi else ["boot"])
    add("/", request["filesystem"], root, [])
    if request["root"]:
        add("/home", request["filesystem"], available - root, [])
    result = {"config_type": "default_layout", "device_modifications": [
        {"device": "/dev/" + request["name"], "partitions": parts, "wipe": True}]}
    if request["key"]:
        result["disk_encryption"] = {"encryption_type": "luks", "partitions": [
            p["obj_id"] for p in parts[1:]], "lvm_volumes": []}
    return result


def memory_file(data):
    fd = os.memfd_create("nodalix-setup", os.MFD_CLOEXEC)
    try:
        # Keep the process mask inherited from sudo. Restrict only this private
        # descriptor, including while the parser opens it via /proc/self/fd.
        os.fchmod(fd, 0o600)
        raw = json.dumps(data).encode()
        require(os.write(fd, raw) == len(raw), "config")
        os.lseek(fd, 0, os.SEEK_SET)
        return fd
    except BaseException:
        os.close(fd)
        raise


def validate_parsed(config, request, layout_data):
    disk = config.disk_config
    require(disk is not None and len(disk.device_modifications) == 1, "config")
    mod = disk.device_modifications[0]
    planned = layout_data["device_modifications"][0]
    require(mod.wipe and str(mod.device_path) == planned["device"], "config")
    require(len(mod.partitions) == len(planned["partitions"]), "config")
    for part, expected in zip(mod.partitions, planned["partitions"], strict=True):
        require(str(part.mountpoint) == expected["mountpoint"] and part.fs_type.value == expected["fs_type"]
                and part.obj_id == expected["obj_id"] and part.status.value == "create"
                and part.start.unit.name == part.length.unit.name == "MiB"
                and part.start.value == expected["start"]["value"]
                and part.length.value == expected["size"]["value"], "config")
    require(mod.get_boot_partition() == mod.partitions[0], "config")
    if request["key"]:
        enc = disk.disk_encryption
        require(enc and enc.encryption_type.value == "luks" and enc.partitions == mod.partitions[1:]
                and enc.encryption_password, "encryption")
    else:
        require(disk.disk_encryption is None, "config")
    users = config.auth_config.users
    require(len(users) == 1 and users[0].username == request["username"] and users[0].sudo
            and users[0].password.enc_password, "account")
    require(config.profile_config.greeter is None, "profile")
    profiles = config.profile_config.profile.current_selection
    require(len(profiles) == 1 and profiles[0].name == "Nodalix", "profile")
    return profiles[0]


def verify_result(profile, request, target):
    # Archinstall may simply warn about incomplete steps on leaving its context.
    # Inspect the installed system before offering a reboot to the user.
    require(getattr(profile, "provisioned", False), "profile")
    session = profile.install_session
    require(session.target == target and not session.post_install_check(), "incomplete")
    name = request["username"]
    etc = target / "etc"

    def record(database, user):
        for line in (etc / database).read_text().splitlines():
            fields = line.split(":")
            if fields[0] == user:
                return fields
        raise ValueError("incomplete")

    user = record("passwd", name)
    require(len(user) == 7 and int(user[2]) > 0 and user[5] == "/home/" + name, "incomplete")
    require((target / "home" / name).stat().st_uid == int(user[2]), "incomplete")
    require(name in record("group", "wheel")[3].split(","), "incomplete")
    password = record("shadow", name)[1]
    require(password and not password.startswith(("!", "*")), "incomplete")
    mounts = set()
    for line in (etc / "fstab").read_text().splitlines():
        fields = line.split()
        if len(fields) >= 3 and not fields[0].startswith("#"):
            mounts.add(fields[1])
    require({"/", "/boot"} <= mounts and (not request["root"] or "/home" in mounts), "incomplete")
    # Resolve the systemd alias inside the target, never through the live root.
    alias = etc / "systemd/system/display-manager.service"
    require(alias.is_symlink(), "incomplete")
    unit = os.path.normpath(os.path.join("/etc/systemd/system", os.readlink(alias)))
    require(unit == "/usr/lib/systemd/system/gdm.service"
            and (target / unit.lstrip("/")).is_file(), "incomplete")
    entry = target / "usr/share/wayland-sessions/nodalix-native.desktop"
    require(entry.is_file() and "Exec=/usr/lib/nodalix/shell/nodalix-compositor --session"
            in entry.read_text().splitlines(), "incomplete")
    desktop = target / "usr/lib/nodalix/shell/nodalix-compositor"
    sessions = target / "var/lib/AccountsService/users" / name
    require(desktop.is_file() and os.access(desktop, os.X_OK), "incomplete")
    require(not sessions.is_symlink() and sessions.is_file(), "incomplete")
    selection = configparser.ConfigParser(interpolation=None)
    selection.optionxform = str
    try:
        selection.read_string(sessions.read_text(encoding="utf-8"))
        require(not selection.defaults() and selection["User"]["Session"] == "nodalix-native"
                and selection["User"]["XSession"] == "nodalix-native"
                and selection["User"]["SessionType"] == "wayland", "incomplete")
        profile.verify_installed_session(target)
    except (configparser.Error, KeyError, OSError, ValueError, subprocess.SubprocessError) as exc:
        raise ValueError("incomplete") from exc


def install(base, request, send, *, check_only=False):
    # Load the same parser, boot checks, disk operations and installation routine
    # as the guided installer. No shell, no config path from the desktop.
    from archinstall.scripts import guided
    from archinstall.lib.models.users import Password
    from archinstall.lib.pacman.pacman import Pacman

    try:
        pwd.getpwnam(request["username"])
    except KeyError:
        pass
    else:
        raise ValueError("account")
    sector = check_disk(request)
    disk = layout(request, sector, Path("/sys/firmware/efi").is_dir())
    credentials = {"users": [{"username": request["username"], "sudo": True,
                               "enc_password": Password(plaintext=request["password"]).enc_password}]}
    if request["key"]:
        credentials["encryption_password"] = request["key"]
    with ExitStack() as stack:
        config_fd = memory_file({**base, **request["settings"], "disk_config": disk})
        stack.callback(os.close, config_fd)
        creds_fd = memory_file(credentials)
        stack.callback(os.close, creds_fd)
        stack.callback(setattr, sys, "argv", sys.argv)
        sys.argv = ["archinstall", "--silent", "--config", f"/proc/self/fd/{config_fd}",
                    "--creds", f"/proc/self/fd/{creds_fd}"]
        handler = guided.ArchConfigHandler()
    cfg = handler.config
    profile = validate_parsed(cfg, request, disk)
    require(handler.args.silent and cfg.bootloader_config is not None and
            cfg.bootloader_config.bootloader.value == base["bootloader_config"]["bootloader"] and
            not guided.validate_bootloader_layout(cfg.bootloader_config, cfg.disk_config), "config")
    target = Path("/mnt")
    require(handler.args.mountpoint == target and target.is_dir() and not target.is_symlink()
            and not target.is_mount() and not any(target.iterdir()), "busy")
    try:
        profile.verify_payload()
    except (ValueError, KeyError, OSError) as exc:
        raise ValueError("profile") from exc
    if check_only:
        send("verified")
        return
    send("network")
    try:
        Pacman.run("-Sy")
    except (Exception, SystemExit) as exc:
        raise ValueError("network") from exc
    mirrors = guided.MirrorListHandler(offline=False, verbose=False)
    disks = guided.FilesystemHandler(cfg.disk_config)
    auth = guided.AuthenticationHandler()
    apps = guided.ApplicationHandler()
    # Do this after network and manifest verification, immediately before writing.
    require(check_disk(request) == sector, "disk")
    send("partition")
    disks.perform_filesystem_operations()
    send("system")
    guided.perform_installation(handler, mirrors, auth, apps)
    verify_result(profile, request, Path("/mnt"))
    os.sync()
    send("complete")


def failure_code(exc):
    # Never relay Archinstall output, exception messages, paths or credentials.
    # An unexpected stack frame cannot introduce new protocol values.
    known = ("request", "confirm", "account", "encryption", "disk", "layout",
             "config", "profile", "busy", "network", "incomplete")
    if isinstance(exc, ValueError) and str(exc) in known:
        return str(exc)
    if isinstance(exc, subprocess.CalledProcessError):
        cmd = exc.cmd
        if isinstance(cmd, (list, tuple)) and len(cmd) >= 4 and cmd[0] == "arch-chroot":
            if cmd[2] == "pacman" and cmd[3] in ("-U", "-Q"):
                return "packages"
            if cmd[2] in ("nodalix-gnome-migrate", "glib-compile-schemas"):
                return "migration"
            if cmd[2] == "python3" and cmd[3] == "/var/cache/nodalix-installer/finish-hardware.py":
                return "hardware"
    phases = {
        "mount_ordered_layout": "mount",
        "sanity_check": "sync",
        "minimal_installation": "base",
        "add_bootloader": "bootloader",
        "install_network_config": "netconfig",
        "create_users": "users",
        "setup_auth": "users",
        "install_profile_config": "desktop",
        "post_install": "deploy",
        "provision": "users",
        "genfstab": "fstab",
    }
    frame = exc.__traceback__
    while frame:
        module = frame.tb_frame.f_globals.get("__name__", "")
        if isinstance(module, str) and module.startswith("archinstall."):
            phase = phases.get(frame.tb_frame.f_code.co_name)
            if phase:
                return phase
        frame = frame.tb_next
    return "failed"


def run(base, regional, *, check_only=False):
    output = os.dup(1)
    def send(event):
        try:
            os.write(output, (event + "\n").encode())
        except BrokenPipeError:
            # Do not interrupt a disk transaction when a window disappears.
            pass

    with open(os.devnull, "wb") as silent:
        os.dup2(silent.fileno(), 1)
        os.dup2(silent.fileno(), 2)
    try:
        send("verify")
        request = parse(sys.stdin.buffer, regional)
        install(base, request, send, check_only=check_only)
    except (Exception, SystemExit) as exc:
        send("error " + failure_code(exc))
        return 1
    return 0
