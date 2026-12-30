"""Acceptance checks run inside the disposable live ISO before recovery QA."""
import os
from pathlib import Path
import pwd
import secrets
import socket
import subprocess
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
                print('NODALIX_NATIVE_LIVE_PASS', flush=True)
                return
        time.sleep(2)
    subprocess.run(['journalctl', '-u', 'nodalix-live', '--no-pager', '-n', '60'], check=False)
    raise RuntimeError(f'Missing live processes: {expected - found.keys()}')


if __name__ == '__main__':
    main()
