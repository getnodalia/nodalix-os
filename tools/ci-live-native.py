"""Acceptance checks run inside the disposable live ISO before recovery QA."""
import os
from pathlib import Path
import pwd
import secrets
import socket
import subprocess
import sys
import time


def processes(uid):
    found = {}
    for entry in Path('/proc').glob('[0-9]*'):
        try:
            if entry.stat().st_uid == uid:
                found[entry.joinpath('exe').readlink().name] = entry
        except (FileNotFoundError, ProcessLookupError, PermissionError):
            continue
    return found


def verify_response(result, filesystem):
    # Never echo helpers' raw output or the request containing credentials.
    lines = result.stdout.splitlines()
    if result.returncode == 0 and lines == ['verify', 'verified']:
        return
    known = {'request', 'confirm', 'account', 'encryption', 'disk', 'layout',
             'config', 'profile', 'busy', 'network', 'incomplete', 'failed'}
    code = lines[-1].removeprefix('error ') if lines and lines[-1].startswith('error ') else ''
    reason = code if code in known else 'unexpected response'
    raise RuntimeError(f'Native setup preflight failed for {filesystem} ({reason})')


def check_plan():
    # Parse real model objects from the Archinstall version shipped by this ISO.
    # The root-only verification mode ends before network or filesystem operations.
    disk = Path('/sys/class/block/vda')
    size = int((disk / 'size').read_text()) * 512
    if size != 64 * 1024**3 or any(disk.glob('vda*')):
        raise RuntimeError('Expected the disposable blank disk')
    sequence = (disk / 'diskseq').read_text().strip()
    for filesystem, root, encrypted in [('ext4', '0', False), ('btrfs', '40960', True)]:
        fields = ['NODUI1', 'es_ES', 'es', 'Europe/Madrid', 'equipo', 'vda',
                  str(size), sequence, filesystem, root, 'nodalixqa', 'BORRAR vda',
                  secrets.token_hex(18), secrets.token_hex(18) if encrypted else '']
        result = subprocess.run(['/usr/local/bin/nodalix-install', '--check-nodui'],
                                input='\n'.join(fields)+'\n', text=True, capture_output=True, timeout=180)
        verify_response(result, filesystem)
        if any(disk.glob('vda*')):
            raise RuntimeError('Preflight modified the virtual disk')


def desktop_client():
    """Run as the disposable live user, outside the compositor and the panel."""
    import ctypes
    from gi.repository import Gio, GLib

    if not Path('/run/archiso/bootmnt').is_dir() or os.getuid() != pwd.getpwnam('nodalix').pw_uid:
        raise RuntimeError('The desktop probe requires the disposable live session')
    # Open a real connection through the on-demand bridge, as X11 apps do.
    xlib = ctypes.CDLL('libX11.so.6')
    xlib.XOpenDisplay.argtypes = [ctypes.c_char_p]
    xlib.XOpenDisplay.restype = ctypes.c_void_p
    xlib.XCloseDisplay.argtypes = [ctypes.c_void_p]
    display = xlib.XOpenDisplay(os.environ['DISPLAY'].encode())
    if not display:
        raise RuntimeError('An X11 client could not connect to the native desktop')
    xlib.XCloseDisplay(display)
    print('Native XWayland connection passed', flush=True)

    bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)

    def read(key):
        answer = bus.call_sync(
            'org.freedesktop.portal.Desktop', '/org/freedesktop/portal/desktop',
            'org.freedesktop.portal.Settings', 'ReadOne',
            GLib.Variant('(ss)', ('org.freedesktop.appearance', key)),
            GLib.VariantType.new('(v)'), Gio.DBusCallFlags.NONE, 30000, None)
        return answer.unpack()[0]

    settings = Gio.Settings.new('org.gnome.desktop.interface')
    key = 'accent-color'
    original = settings.get_user_value(key)
    scheme = read('color-scheme')
    if scheme not in (0, 1, 2):
        raise RuntimeError('Invalid public color scheme')
    before = read(key)
    choice = 'blue' if settings.get_string(key) == 'red' else 'red'
    expected = (53, 132, 228) if choice == 'blue' else (230, 45, 66)
    try:
        if not settings.set_string(key, choice):
            raise RuntimeError('The live desktop refused the accent change')
        Gio.Settings.sync()
        deadline = time.monotonic() + 30
        while time.monotonic() < deadline:
            rgb = read(key)
            if rgb != before and tuple(round(channel * 255) for channel in rgb) == expected:
                break
            time.sleep(.25)
        else:
            raise RuntimeError('An external client did not receive the new accent')
        if read('color-scheme') != scheme:
            raise RuntimeError('The accent change affected the color scheme')
    finally:
        if original is None:
            settings.reset(key)
        else:
            settings.set_value(key, original)
        Gio.Settings.sync()
    print('Native appearance portal passed', flush=True)


def check_desktop(uid, env):
    user = pwd.getpwuid(uid)
    runtime = f'/run/user/{uid}'
    child_env = dict(HOME=user.pw_dir, USER=user.pw_name, PATH='/usr/bin',
                     XDG_RUNTIME_DIR=runtime, XDG_CURRENT_DESKTOP='Nodalix',
                     DBUS_SESSION_BUS_ADDRESS=f'unix:path={runtime}/bus',
                     DISPLAY=os.fsdecode(env[b'DISPLAY']),
                     WAYLAND_DISPLAY=os.fsdecode(env[b'WAYLAND_DISPLAY']))
    subprocess.run(['/usr/bin/python', '-I', '-', '--desktop-client'],
                   input=Path(__file__).read_bytes(), user=uid, group=user.pw_gid,
                   extra_groups=(), cwd=user.pw_dir, env=child_env, timeout=120, check=True)


def main():
    uid = pwd.getpwnam('nodalix').pw_uid
    expected = {'nodalix-compositor', 'nodalix-panel', 'nodalix-dock',
                'nodalix-settings', 'nodalix-notifications'}
    deadline = time.monotonic() + 300
    while time.monotonic() < deadline:
        found = processes(uid)
        if 'gnome-shell' in found or 'mutter' in found:
            raise RuntimeError('The compatibility desktop started on the native ISO path')
        if expected <= found.keys():
            app = found['nodalix-settings']
            if b'--install' not in (app / 'cmdline').read_bytes().split(b'\0'):
                raise RuntimeError('Settings is not in installer mode')
            env = dict(item.split(b'=', 1) for item in (app / 'environ').read_bytes().split(b'\0') if b'=' in item)
            display = Path('/run/user') / str(uid) / os.fsdecode(env[b'WAYLAND_DISPLAY'])
            with socket.socket(socket.AF_UNIX) as channel:
                channel.settimeout(4)
                channel.connect(str(display))
            time.sleep(4)
            if all(found[name] == processes(uid).get(name) for name in expected):
                check_plan()
                check_desktop(uid, env)
                print('NODALIX_NATIVE_LIVE_PASS', flush=True)
                return
        time.sleep(2)
    subprocess.run(['journalctl', '-u', 'nodalix-live', '--no-pager', '-n', '60'], check=False)
    raise RuntimeError(f'Missing live processes: {expected - found.keys()}')


if __name__ == '__main__':
    if sys.argv[1:] == ['--desktop-client']:
        desktop_client()
    else:
        main()
