#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Exercise the graphical ISO on a new, private QEMU disk and boot it without CD.

This runs on the VM host. Only keys, tablet events and screenshots cross the
display boundary. No guest agent, changes to the ISO, autologin or host disks.
"""
import argparse
import csv
import hashlib
import io
import json
import os
from pathlib import Path
import secrets
import selectors
import subprocess
import tempfile
import time
import unicodedata


ACCOUNT = "marina"
SIZE = 64 * 1024**3


def verify_iso(iso):
    if iso.is_symlink() or not iso.is_file() or iso.suffix != '.iso':
        raise ValueError('Expected a regular ISO')
    sums = iso.parent/'SHA256SUMS'
    matches = [line.split()[0] for line in sums.read_text().splitlines()
               if len(line.split()) == 2 and Path(line.split()[1]).name == iso.name]
    with iso.open('rb') as source:
        actual = hashlib.file_digest(source, 'sha256').hexdigest()
    if matches != [actual]:
        raise ValueError('Missing, duplicate or wrong ISO checksum')
    return actual


def machine(directory, iso):
    # The caller always creates a TemporaryDirectory. Never take a drive
    # path or any QEMU options from the guest or the command line.
    disk = directory/'system.raw'
    if iso is not None:
        with disk.open('xb') as empty:
            empty.truncate(SIZE)
    if disk.is_symlink() or not disk.is_file() or disk.stat().st_size != SIZE:
        raise ValueError('Invalid VM disk')
    kvm = os.access('/dev/kvm', os.R_OK | os.W_OK)
    cmd = ['qemu-system-x86_64', '-nodefaults', '-no-user-config', '-no-reboot',
           '-accel', 'kvm' if kvm else 'tcg', '-cpu', 'host' if kvm else 'max',
           '-smp', '2', '-m', '4608', '-display', 'none', '-qmp', 'stdio',
           '-device', 'virtio-vga,xres=1440,yres=900', '-device', 'qemu-xhci',
           '-device', 'usb-tablet', '-nic', 'user,model=virtio-net-pci',
           '-drive', 'file=system.raw,format=raw,if=virtio']
    if iso is not None:
        cmd.extend(['-cdrom', str(iso), '-boot', 'order=d,strict=on'])
    else:
        cmd.extend(['-boot', 'order=c,strict=on'])
    return cmd


def normalize(text):
    return ''.join(c for c in unicodedata.normalize('NFKD', text.lower()) if c.isalnum())


def words(frame):
    result = subprocess.run(['tesseract', 'stdin', 'stdout', '-l', 'spa+eng',
                             '--psm', '11', 'tsv'], input=frame, capture_output=True,
                            timeout=25, check=True, env=dict(os.environ, OMP_THREAD_LIMIT='1'))
    rows = csv.DictReader(io.StringIO(result.stdout.decode()), delimiter='\t', quoting=csv.QUOTE_NONE)
    return [(normalize(row['text']), int(row['left']) + int(row['width'])//2,
             int(row['top']) + int(row['height'])//2) for row in rows if row['text'].strip()]


def find(items, name, *, right=False):
    for text, x, y in items:
        if text == name and (not right or x > 940):
            return x, y
    return None


class Movie:
    """Encode the real display samples, trimming repeated frames during long waits."""

    def __init__(self, path):
        self.video = subprocess.Popen([
            'ffmpeg', '-v', 'error', '-nostdin', '-n', '-f', 'image2pipe', '-framerate', '6',
            '-vcodec', 'ppm', '-i', '-', '-vf',
            'scale=1440:900:force_original_aspect_ratio=decrease,pad=1440:900:(ow-iw)/2:(oh-ih)/2,fps=24',
            '-c:v', 'libx264', '-preset', 'veryfast', '-crf', '17', '-pix_fmt', 'yuv420p',
            '-movflags', '+faststart', '-an', str(path)], stdin=subprocess.PIPE)
        self.last = None

    def add(self, data, count=1):
        digest = hashlib.sha256(data).digest()
        if count == 1 and self.last == digest:
            return
        self.last = digest
        for _ in range(count):
            self.video.stdin.write(data)

    def close(self):
        self.video.stdin.close()
        if self.video.wait(timeout=120):
            raise RuntimeError('Could not encode the display')


class VM:
    def __init__(self, directory, iso, movie):
        self.movie = movie
        self.frame = directory/'screen.ppm'
        self.proc = subprocess.Popen(machine(directory, iso), cwd=directory,
                                     stdin=subprocess.PIPE, stdout=subprocess.PIPE, bufsize=0)
        self.pending = b''
        self.selector = selectors.DefaultSelector()
        self.selector.register(self.proc.stdout, selectors.EVENT_READ)

    def read(self):
        while b'\n' not in self.pending:
            if not self.selector.select(timeout=45):
                raise TimeoutError('No QMP response')
            block = os.read(self.proc.stdout.fileno(), 65536)
            if not block:
                raise RuntimeError('VM stopped before verification')
            self.pending += block
        line, self.pending = self.pending.split(b'\n', 1)
        return json.loads(line)

    def qmp(self, command, **args):
        data = json.dumps({'execute': command, 'arguments': args})+'\n'
        self.proc.stdin.write(data.encode())
        while True:
            result = self.read()
            if 'error' in result:
                raise RuntimeError('QMP command failed: '+command)
            if 'return' in result:
                return result['return']

    def __enter__(self):
        try:
            if 'QMP' not in self.read():
                raise RuntimeError('Missing QMP greeting')
            self.qmp('qmp_capabilities')
            return self
        except BaseException:
            self.stop()
            raise

    def stop(self):
        self.selector.close()
        if self.proc.poll() is None:
            self.proc.terminate()
            try:
                self.proc.wait(timeout=12)
            except subprocess.TimeoutExpired:
                self.proc.kill()
                self.proc.wait()

    def __exit__(self, *exc):
        self.stop()

    def sample(self, count=1):
        self.qmp('screendump', filename='screen.ppm')
        data = self.frame.read_bytes()
        if not data.startswith(b'P6\n'):
            raise RuntimeError('Expected a QEMU PPM frame')
        self.size = tuple(map(int, data.split(b"\n", 2)[1].split()))
        self.movie.add(data, count)
        return data

    def record(self, seconds):
        end = time.monotonic() + seconds
        while time.monotonic() < end:
            self.sample()
            time.sleep(.17)

    def wait(self, label, predicate, timeout=100, interval=1):
        deadline = time.monotonic() + timeout
        print('Waiting for', label, flush=True)
        while time.monotonic() < deadline:
            frame = self.sample()
            found = words(frame)
            if predicate(found):
                self.movie.add(frame, 10)
                print('Observed', label, flush=True)
                return found
            if interval > 2:
                time.sleep(interval)
            else:
                self.record(interval)
        raise TimeoutError(label)

    def key(self, *keys):
        self.qmp('send-key', keys=[dict(type='qcode', data=k) for k in keys], **{'hold-time': 60})
        time.sleep(.14)

    def type_text(self, text):
        for char in text:
            if char == ' ':
                self.key('spc')
            elif char.isupper():
                self.key('shift', char.lower())
            else:
                self.key(char)

    def click(self, x, y):
        w, h = self.size
        if not 0 <= x < w or not 0 <= y < h:
            raise RuntimeError('Control outside the VM display')
        self.qmp('input-send-event', events=[
            dict(type='abs', data=dict(axis='x', value=int(x * 32767 / w))),
            dict(type='abs', data=dict(axis='y', value=int(y * 32767 / h)))])
        self.record(.4)
        for down in (True, False):
            self.qmp('input-send-event', events=[dict(type='btn', data=dict(button='left', down=down))])
            time.sleep(.15)
        self.record(.9)


def has(*names):
    return lambda rows: all(find(rows, name) for name in names)


def destination(rows):
    # The ISO is read-only. Only proceed on a single 64 GiB choice on the
    # exclusively created disk. Never infer a different target from OCR.
    choices = [(x, y) for name, x, y in rows if name == 'elegir' and x > 940 and y < 720]
    if len(choices) != 1:
        return None
    x, y = choices[0]
    if not any(w in ('640', '64') and abs(at-y) < 14 for w, _, at in rows):
        return None
    return x, y


def review(rows):
    return has('confirma', 'particiones', 'devvda', 'escribe', 'borrar')(rows)


def install(vm, password):
    vm.wait('NodUI', has('bienvenido', 'nodalix', 'teclado'), 480)
    if vm.size != (1440, 900):
        raise RuntimeError(f'Unexpected display {vm.size}')
    vm.key('alt', 'f4')
    vm.key('meta_l', 'm')
    vm.wait('protected installer', has('bienvenido', 'teclado'), 30)
    vm.click(1232, 826)
    disks = vm.wait('single blank 64 GiB disk', destination)
    vm.click(*destination(disks))
    plan = vm.wait('partition plan', has('separar', 'sistema', 'archivos'))
    vm.click(1256, find(plan, 'separar')[1] + 10)
    vm.wait('separate home', has('separar', '48'))
    vm.click(1234, 826)
    form = vm.wait('account form', has('administrador', 'usuario', 'repetir'))
    name_y = find(form, 'usuario')[1]
    repeat_y = find(form, 'repetir')[1]
    if not 75 < repeat_y - name_y < 112:
        raise RuntimeError('Unexpected account controls')
    vm.click(1060, name_y)
    vm.type_text(ACCOUNT)
    # No stills while injecting disposable credentials. Never write these
    # keys to command lines, logs, the host filesystem or the evidence.
    for y in ((name_y+repeat_y)//2, repeat_y):
        vm.click(1060, y)
        vm.type_text(password)
        time.sleep(1)
    vm.click(1220, 826)
    confirmation = vm.wait('review of /dev/vda', review)
    vm.click(1070, find(confirmation, 'escribe')[1])
    vm.type_text('BORRAR vda')
    vm.record(1)
    vm.click(1220, 826)
    vm.wait('installation started', has('instalando', 'nodalix'), 90)
    ready = vm.wait('installation completed', has('listo', 'reiniciar'), 3000, 8)
    # No second boot with the CD attached. -no-reboot exits at guest reset.
    vm.click(*find(ready, 'reiniciar'))
    if vm.proc.wait(timeout=180):
        raise RuntimeError('Installation did not exit normally')


def first_boot(vm, password):
    login = vm.wait('GDM on the installed disk', has(ACCOUNT), 480)
    vm.click(*find(login, ACCOUNT))
    vm.wait('password prompt', lambda rows: find(rows, 'contrasena') or find(rows, 'password'), 50)
    vm.type_text(password)
    vm.key('ret')
    time.sleep(7)
    vm.record(8)
    # Verify the active session from a terminal launched by its own shortcut.
    vm.key('meta_l', 'ret')
    vm.record(5)
    vm.type_text('whoami')
    vm.key('ret')
    vm.type_text('lsblk')
    vm.key('ret')
    vm.wait('installed user and virtio root', has(ACCOUNT, 'vda'), 45)
    # The system keyboard is Spanish. Physical slash types a hyphen there.
    # GDM can keep the US map on the first login. Try both layouts.
    for minus in ('slash', 'minus'):
        vm.type_text('ps ')
        vm.key(minus)
        vm.type_text('C nodalix')
        vm.key(minus)
        vm.type_text('compositor ')
        vm.key(minus)
        vm.type_text('o args')
        vm.key('ret')
        vm.record(2)
        text = ''.join(word for word, _, _ in words(vm.sample()))
        if 'nodalixcompositorsession' in text or ('nodalixcompositor' in text and 'session' in text):
            break
    else:
        raise RuntimeError('Native compositor not confirmed on first boot')
    vm.sample(14)
    vm.type_text('exit')
    vm.key('ret')
    vm.record(3)
    vm.sample(12)
    vm.key('meta_l', 'spc')
    vm.record(2)
    vm.sample(12)
    vm.key('esc')
    vm.record(1)
    print('NODALIX_INSTALLED_NATIVE_PASS', flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('iso', type=Path)
    parser.add_argument('evidence', type=Path)
    args = parser.parse_args()
    digest = verify_iso(args.iso)
    if not os.access('/dev/kvm', os.R_OK | os.W_OK):
        print('No KVM. Using software emulation.', flush=True)
    args.evidence.mkdir(exist_ok=False, parents=True)
    print('ISO SHA256', digest, flush=True)
    password = secrets.token_hex(12)
    with tempfile.TemporaryDirectory(prefix='nodalix-test-') as name:
        tmp = Path(name)
        movie = Movie(args.evidence/'session.mp4')
        try:
            with VM(tmp, args.iso.resolve(), movie) as vm:
                install(vm, password)
            with VM(tmp, None, movie) as vm:
                first_boot(vm, password)
        finally:
            movie.close()
    (args.evidence/'verified.json').write_text(json.dumps({
        'iso_sha256': digest, 'root_disk': 'vda', 'session': 'nodalix-native',
        'cdrom_on_second_boot': False, 'user': ACCOUNT,
    })+'\n')


if __name__ == '__main__':
    main()
