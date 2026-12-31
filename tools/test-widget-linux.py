#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Run only on a disposable Linux desktop. Check real file reads and GUI startup."""
import ctypes
import hashlib
import json
import os
from pathlib import Path
import re
import select
import signal
import subprocess as sp
import sys
import tempfile
import time

# Update URLs and GitHub release asset digests together. Never execute an
# unverified download, install globally or grant privileges to an AppImage.
IMAGES = {
    "pluma": (
        "https://github.com/getnodalia/pluma/releases/download/v0.11.0/pluma-0.11.0-linux-x86_64.AppImage",
        "788dc22d326f503be96f138c075539fcef42c2966f7b2542610cf869f267cc94",
    ),
    "lienzo": (
        "https://github.com/getnodalia/lienzo/releases/download/v0.10.0/lienzo-0.10.0-linux-x86_64.AppImage",
        "0efa39e10d61289e0a54d8412ddeec48e4b00679a07a1544eac9486f57f0aecc",
    ),
    "lamina": (
        "https://github.com/getnodalia/lamina/releases/download/v0.21.0/lamina-0.21.0-linux-x86_64.AppImage",
        "ca56e2ba6ce92170b97c14fbc7fb225cefe56eff39b686f1b2aec4cdf86203ce",
    ),
    "torno": (
        "https://github.com/getnodalia/torno/releases/download/v0.7.0/torno-0.7.0-linux-x86_64.AppImage",
        "67e94061fe1877b7cf6ea923002950d7540316bc962bec7c6160baeb15ef4565",
    ),
    "forja": (
        "https://github.com/getnodalia/forja/releases/download/v0.23.0/forja-0.23.0-linux-x86_64.AppImage",
        "38dcc53bf228d87c19a3f9ed4778ccff225dd56adccbdfa7d7317e8473e928de",
    ),
    "codigo": (
        "https://github.com/getnodalia/codigo/releases/download/v0.27.0/codigo-0.27.0-linux-x86_64.AppImage",
        "4c66b215b3a6833b763063bbc4252b5f35001f381ad98808fbf5a90cfdb663c7",
    ),
    "trama": (
        "https://github.com/getnodalia/trama/releases/download/v0.14.0/trama-0.14.0-linux-x86_64.AppImage",
        "057588d04bb16591aef6c6debb42b090a30e4c02926a5495aceee50c729e4727",
    ),
    "anima": (
        "https://github.com/getnodalia/anima/releases/download/v0.8.0/anima-0.8.0-linux-x86_64.AppImage",
        "809819443d8b034eb933f1834e306341cb2bee0d3dc3a18b76f23fa3bf55c147",
    ),
    "celdas": (
        "https://github.com/getnodalia/celdas/releases/download/v0.32.0/celdas-0.32.0-linux-x86_64.AppImage",
        "a0a9862aea85a2fe0dc6692812a6d6019a443662c4c46e454820037b06cb2094",
    ),
    "letra": (
        "https://github.com/getnodalia/letra/releases/download/v0.22.0/letra-0.22.0-linux-x86_64.AppImage",
        "76dbe2b2a06c7d4e0684cfb7c69ced3c59a31f8468c19955356bfb8454a97030",
    ),
    "papel": (
        "https://github.com/getnodalia/papel/releases/download/v0.9.0/papel-0.9.0-linux-x86_64.AppImage",
        "ed84edb13fe277e6cb644f873d1ab1ad7f531e8a2dd466c31c7dadaddecb24c9",
    ),
}
SYSTEM = ("org.inkscape.Inkscape", "libreoffice-calc", "libreoffice-writer",
          "libreoffice-impress")


def install(name, root):
    url, digest = IMAGES[name]
    image = root / "release.AppImage"
    sp.run(["curl", "--proto", "=https", "--proto-redir", "=https", "-fsSL",
            "--retry", "3", "--max-time", "90", url, "-o", image], check=True)
    with image.open("rb") as stream:
        if hashlib.file_digest(stream, "sha256").hexdigest() != digest:
            raise ValueError(f"{name}: release digest mismatch")
    image.chmod(0o700)
    sp.run([image, "--appimage-extract"], cwd=root, stdout=sp.DEVNULL,
           timeout=45, check=True)
    entry = root / "squashfs-root" / "AppRun"
    if not os.access(entry, os.X_OK):
        raise ValueError("Missing AppRun")
    app = "os.nodalix.nxpm." + name
    desktop = root / "data" / "applications" / (app + ".desktop")
    desktop.parent.mkdir(parents=True)
    desktop.write_text(f"[Desktop Entry]\nType=Application\nName={name}\nExec={entry} %F\n")
    return app


def windows():
    result = sp.run(["xdotool", "search", "--onlyvisible", "--name", "."],
                    capture_output=True, timeout=5)
    visible = {}
    for value in result.stdout.splitlines():
        if not value.isdigit():
            continue
        win = int(value)
        title = sp.run(["xdotool", "getwindowname", str(win)], capture_output=True, timeout=5)
        if title.returncode == 0:
            try:
                visible[win] = title.stdout.decode("utf-8").strip()
            except UnicodeDecodeError:
                # X11 WM_NAME can be Latin-1 even when _NET_WM_NAME is UTF-8.
                visible[win] = title.stdout.decode("latin-1").strip()
    return visible


class ClientMessage(ctypes.Structure):
    _fields_ = [("kind", ctypes.c_int), ("serial", ctypes.c_ulong),
                ("synthetic", ctypes.c_int), ("display", ctypes.c_void_p),
                ("window", ctypes.c_ulong), ("protocol", ctypes.c_ulong),
                ("format", ctypes.c_int), ("data", ctypes.c_long * 5)]


def close_document(window):
    # Xvfb has no window manager. Send its standard close request to this
    # specific window, giving the app time to release its own document locks.
    x = ctypes.CDLL("libX11.so.6")
    x.XOpenDisplay.restype = ctypes.c_void_p
    x.XInternAtom.restype = ctypes.c_ulong
    display = ctypes.c_void_p(x.XOpenDisplay(None))
    if not display.value:
        raise RuntimeError("Missing test display")
    try:
        protocols = x.XInternAtom(display, b"WM_PROTOCOLS", 0)
        delete = x.XInternAtom(display, b"WM_DELETE_WINDOW", 0)
        event = (ctypes.c_long * 24)()  # XEvent union
        msg = ClientMessage.from_buffer(event)
        msg.kind, msg.display, msg.window = 33, display, window
        msg.protocol, msg.format, msg.data[0] = protocols, 32, delete
        if not x.XSendEvent(display, ctypes.c_ulong(window), 0, ctypes.c_long(0), event):
            raise RuntimeError("Could not request window close")
        x.XSync(display, 0)
    finally:
        x.XCloseDisplay(display)


def launch(args, path, env, action, name):
    # IN_ACCESS is stronger than checking argv, stat or even open. The
    # watcher runs only after the Rust test exits, in a fresh temporary home.
    libc = ctypes.CDLL(None, use_errno=True)
    fd = libc.inotify_init1(os.O_CLOEXEC | os.O_NONBLOCK)
    if fd < 0:
        raise OSError(ctypes.get_errno(), "inotify_init1")
    try:
        if libc.inotify_add_watch(fd, os.fsencode(path), 1) < 0:
            raise OSError(ctypes.get_errno(), "inotify_add_watch")
        previous = windows()
        with (path.parent / "app.log").open("wb") as log:
            proc = sp.Popen(args, env=env, cwd=path.parent, start_new_session=True,
                            stdout=log, stderr=sp.STDOUT)
            try:
                read, since, titles = False, None, set()
                deadline = time.monotonic() + 25
                while time.monotonic() < deadline and proc.poll() is None:
                    read = read or bool(select.select([fd], [], [], 0)[0])
                    titles = {win: title for win, title in windows().items() if win not in previous}
                    # These versions use a fixed application title. All other
                    # editors must identify this exact project in the title.
                    static = {"lamina": "Lámina", "forja": "Forja", "codigo": "Código"}
                    found = next((win for win, title in titles.items()
                                  if path.stem in title or static.get(name) == title), None)
                    if read and found:
                        since = since or time.monotonic()
                        if time.monotonic() - since >= 2:
                            if name.startswith("libreoffice-"):
                                # Close the entire suite, including its Start Center.
                                sp.run(["xdotool", "windowfocus", str(found), "key",
                                        "--clearmodifiers", "ctrl+q"], check=True, timeout=4)
                            else:
                                close_document(found)
                            try:
                                proc.wait(timeout=6)
                            except sp.TimeoutExpired:
                                if found in windows():
                                    raise RuntimeError(f"{action} document did not close: {windows()}") from None
                            print(action, "read", path.name, "window", titles[found], flush=True)
                            return
                    else:
                        since = None
                    time.sleep(0.25)
                raise RuntimeError(f"{action} read={read}, windows={titles}, exit={proc.poll()}")
            finally:
                for sig in (signal.SIGTERM, signal.SIGKILL):
                    if proc.poll() is not None:
                        break
                    try:
                        os.killpg(proc.pid, sig)
                    except ProcessLookupError:
                        break
                    time.sleep(0.3)
                proc.wait(timeout=5)
    finally:
        os.close(fd)


def office_profile(profile):
    # Fresh LibreOffice profiles display a modal welcome window over the
    # document. Suppress only onboarding in this disposable XDG home.
    settings = profile / ".config/libreoffice/4/user/registrymodifications.xcu"
    settings.parent.mkdir(parents=True)
    settings.write_text("""<?xml version="1.0" encoding="UTF-8"?>
<oor:items xmlns:oor="http://openoffice.org/2001/registry">
 <item oor:path="/org.openoffice.Office.Common/Misc">
  <prop oor:name="ShowTipOfTheDay" oor:op="fuse"><value>false</value></prop>
  <prop oor:name="FirstRun" oor:op="fuse"><value>false</value></prop>
 </item>
 <item oor:path="/org.openoffice.Setup/Product">
  <prop oor:name="WhatsNew" oor:op="fuse"><value>false</value></prop>
  <prop oor:name="WhatsNewDialog" oor:op="fuse"><value>false</value></prop>
 </item>
</oor:items>
""")


def check(name, panel, root):
    app = install(name, root) if name in IMAGES else name
    report = root / "commands.json"
    env = dict(os.environ, HOME=str(root), XDG_DATA_HOME=str(root / "data"),
               XDG_CONFIG_HOME=str(root / "config"), XDG_CACHE_HOME=str(root / "cache"),
               NODALIX_WIDGET_TEST_APP=app, NODALIX_WIDGET_REPORT=str(report))
    env.pop("WAYLAND_DISPLAY", None)
    sp.run([panel, "installed_widget_roundtrip", "--nocapture"], check=True,
           cwd=root, env=env, timeout=30)
    data = json.loads(report.read_text())
    path, = root.glob("Proyecto número 1.*")
    if path.is_symlink() or not path.is_file() or str(path) != data["path"]:
        raise RuntimeError("Unexpected project destination")
    original = path.read_bytes()
    for action, args in zip(("new", "open", "recent"), data["commands"], strict=True):
        # Do not simulate a crash on the next launch. Each action starts
        # with a pristine profile, while opening the same on-disk project.
        profile = root / action
        profile.mkdir()
        if name.startswith("libreoffice-"):
            office_profile(profile)
        isolated = dict(env, HOME=str(profile), XDG_CONFIG_HOME=str(profile / ".config"),
                        XDG_STATE_HOME=str(profile / "state"), XDG_CACHE_HOME=str(profile / "cache"),
                        XDG_DATA_HOME=str(profile / "data"))
        launch(args, path, isolated, action, name)
        if name.startswith("libreoffice-") and (root / f".~lock.{path.name}#").exists():
            raise RuntimeError("LibreOffice did not release its document lock")
        if path.read_bytes() != original:
            raise RuntimeError("The launch changed the project")


def panel_output(target, binary):
    # Cargo can use either the deps layout or a per-unit build directory.
    match = re.fullmatch(r"nodalix_panel-([a-f0-9]{16})", binary.name)
    if not match:
        return False
    unit = match.group(1)
    debug = target / "debug"
    return binary.parent in (debug / "deps", debug / "build" / "nodalix-shell" / unit / "out")


def main():
    manifest = Path(os.environ["RUNNER_TEMP"]) / "panel.jsonl"
    if sys.argv[1:] != [str(manifest)] or manifest.is_symlink():
        raise ValueError("Expected the runner's build manifest")
    with manifest.open() as stream:
        panel, = [v["executable"] for v in map(json.loads, stream)
                  if v.get("executable") and v["target"]["name"] == "nodalix-panel"
                  and v["profile"]["test"]]
    workspace = Path(__file__).resolve().parents[1] / "compositor"
    metadata = sp.check_output(["cargo", "+stable", "metadata", "--locked", "--no-deps",
                                "--format-version=1"], cwd=workspace, timeout=30)
    target = Path(json.loads(metadata)["target_directory"]).resolve()
    binary = Path(panel).resolve(strict=True)
    if not panel_output(target, binary) or not os.access(binary, os.X_OK):
        raise ValueError(f"Expected a locally built panel under {target}, got {binary}")
    print("Panel executable", binary, flush=True)
    failures = []
    for name in (*SYSTEM, *IMAGES):
        print(f"::group::{name}", flush=True)
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            try:
                check(name, panel, root)
            except Exception as error:
                failures.append(name)
                print(f"::error::{name}: {error}")
                log = root / "app.log"
                if log.exists():
                    print(log.read_text(errors="replace")[-1400:])
        print("::endgroup::", flush=True)
    if failures:
        sys.exit("Failed applications: " + ", ".join(failures))


if __name__ == "__main__":
    main()
