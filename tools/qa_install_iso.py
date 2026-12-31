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


def words(frame, *, layout=11, languages="spa+eng"):
    result = subprocess.run(['tesseract', 'stdin', 'stdout', '-l', languages,
                             '--psm', str(layout), 'tsv'], input=frame, capture_output=True,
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

    def wait(self, label, predicate, timeout=100, interval=1, *, reader=words):
        deadline = time.monotonic() + timeout
        print('Waiting for', label, flush=True)
        while time.monotonic() < deadline:
            frame = self.sample()
            found = reader(frame)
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
                keys = ['spc']
            elif char.isascii() and char.isalnum():
                keys = ['shift', char.lower()] if char.isupper() else [char]
            else:
                raise ValueError('Unsupported input character')
            # Submit spaces as well as letters as one batch. A delayed key-up
            # in TCG can otherwise repeat characters or split command arguments.
            self.qmp('input-send-event', events=[
                dict(type='key', data=dict(down=pressed, key=dict(type='qcode', data=key)))
                for pressed, codes in [(True, keys), (False, reversed(keys))]
                for key in codes])
            time.sleep(.25)

    def click(self, x, y):
        self.send_click(x, y)
        self.record(2)

    def send_click(self, x, y):
        w, h = self.size
        if not 0 <= x < w or not 0 <= y < h:
            raise RuntimeError('Control outside the VM display')
        self.qmp('input-send-event', events=[
            dict(type='abs', data=dict(axis='x', value=int(x * 32767 / w))),
            dict(type='abs', data=dict(axis='y', value=int(y * 32767 / h)))])
        self.record(1.2)
        for down in (True, False):
            self.qmp('input-send-event', events=[dict(type='btn', data=dict(button='left', down=down))])
            time.sleep(.15)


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


def completed(rows):
    if has('revisa', 'discos', 'detectados')(rows):
        raise RuntimeError('Installer returned to disk selection after an error')
    # The white label on a dark primary button is not always recognized.
    # Require the verified summary for this exact user and disk regardless.
    return has('nodalix', 'listo', 'verificada', 'devvda', ACCOUNT, 'retira')(rows)


def summary_words(frame):
    rows = words(frame)
    if completed(rows) or not any(word in ('listo', 'verificada', 'retira') for word, _, _ in rows):
        return rows
    # The small slashes in /dev/vda can look like letters at native size.
    # Magnify the content panel of this same 1440x900 frame. Each pass must
    # independently satisfy every check, including the account and disk.
    left = 560
    for scale in (2, 3):
        zoom = subprocess.run([
            'ffmpeg', '-v', 'error', '-i', 'pipe:0', '-vf',
            f'crop=iw-{left}:ih:{left}:0,scale=iw*{scale}:ih*{scale}:flags=lanczos',
            '-frames:v', '1', '-f', 'image2pipe', '-vcodec', 'ppm', 'pipe:1',
        ], input=frame, capture_output=True, check=True, timeout=15)
        enlarged = words(zoom.stdout)
        if completed(enlarged):
            return [(word, left + x // scale, y // scale) for word, x, y in enlarged]
    return rows


def restart_position(rows):
    if not completed(rows):
        raise ValueError('No verified installation')
    # At the checked 1440x900 size, the single restart button immediately
    # follows the instruction to remove the medium. Never click the footer.
    x, y = find(rows, 'retira')
    button = find(rows, 'reiniciar') or (x + 25, y + 42)
    if not (560 < button[0] < 730 and y + 20 < button[1] < min(y + 72, 760)):
        raise ValueError('Unexpected restart button position')
    return button


def restart(vm, ready):
    # With -no-reboot the guest reset closes QMP. Once button release is
    # acknowledged, wait for a clean exit without requesting another frame.
    vm.send_click(*restart_position(ready))
    if vm.proc.wait(timeout=180):
        raise RuntimeError('Installation did not exit normally')


def install(vm, password):
    vm.wait('NodUI', has('bienvenido', 'nodalix', 'teclado'), 480)
    if vm.size != (1440, 900):
        raise RuntimeError(f'Unexpected display {vm.size}')
    vm.key('alt', 'f4')
    vm.key('meta_l', 'm')
    vm.wait('protected installer', has('bienvenido', 'teclado'), 30)
    vm.click(1232, 826)
    try:
        disks = vm.wait('single blank 64 GiB disk', destination, 35)
    except TimeoutError:
        # Only the navigation away from the welcome page can be retried.
        if has('bienvenido', 'teclado')(words(vm.sample())):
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
    vm.wait('account name', has(ACCOUNT, 'repetir'), 45)
    # No stills while injecting disposable credentials. Never write these
    # keys to command lines, logs, the host filesystem or the evidence.
    for y in ((name_y+repeat_y)//2, repeat_y):
        vm.click(1060, y)
        time.sleep(6)
        vm.type_text(password)
        time.sleep(8)
    vm.click(1220, 826)
    confirmation = vm.wait('review of /dev/vda', review)
    vm.click(1070, find(confirmation, 'escribe')[1])
    time.sleep(5)
    vm.type_text('BORRAR vda')
    vm.record(5)
    vm.wait('confirmed device', lambda rows: review(rows) and find(rows, 'borrar', right=True), 45)
    vm.click(1220, 826)
    vm.wait('installation started', has('instalando', 'nodalix'), 90)
    ready = vm.wait('installation completed', completed, 3000, 8, reader=summary_words)
    restart(vm, ready)


def first_boot_words(frame, predicate):
    rows = words(frame)
    if predicate(rows):
        return rows
    # Sparse OCR can miss the white account name inside the dark GDM tile.
    # Isolate light text, then try plain enlargement for light backgrounds.
    # Require a full match on one rendering of the current frame.
    for prefix in ("format=gray,lut=y='if(gt(val,156),0,255)',", ''):
        zoom = subprocess.run([
            'ffmpeg', '-v', 'error', '-i', 'pipe:0', '-vf',
            prefix + 'scale=iw*2:ih*2:flags=lanczos',
            '-frames:v', '1', '-f', 'image2pipe', '-vcodec', 'ppm', 'pipe:1',
        ], input=frame, capture_output=True, check=True, timeout=15)
        result = [(word, x // 2, y // 2) for word, x, y in words(zoom.stdout)]
        if predicate(result):
            return result
    return rows


def terminal_body(rows):
    return [(word, x, y) for word, x, y in rows
            if 280 <= x < 1160 and 240 <= y < 780]


def terminal_account(rows):
    return find(terminal_body(rows), ACCOUNT)


def installed_user_and_disk(rows):
    return has(ACCOUNT, 'vda')(terminal_body(rows))


def native_session(rows):
    # Do not concatenate the command echo with unrelated words in the tab,
    # panel or another line. The process and its session argument must appear
    # together on a line in the terminal output.
    body = terminal_body(rows)
    for word, x, y in body:
        if word.endswith('nodalixcompositorsession'):
            return True
        if word.endswith('nodalixcompositor') and any(
                argument == 'session' and at_x > x and abs(at_y - y) <= 8
                for argument, at_x, at_y in body):
            return True
    return False


def desktop_panel(rows):
    # The Spanish Shell draws its search button at the left of the top bar.
    # A match in a window or in the centre of the greeter is not sufficient.
    return any(word == 'buscar' and 8 <= x < 100 and 0 <= y < 36
               for word, x, y in rows)


def terminal_prompt(rows):
    # The panel and the tab can already show the user@host title while
    # the shell is still starting. Wait for the prompt in the terminal body.
    return find(terminal_body(rows), ACCOUNT + 'nodalix')


def terminal_words(frame, predicate):
    # The default 900x560 terminal is centered on the 1440x900 desktop.
    # Exclude window decorations and read the monospace lines as a block.
    if frame.split(b'\n', 2)[1] == b'1440 900':
        # Light-on-dark text and sparse console output can be misread by the
        # block OCR. Re-read the same frame with contrast and sparse layout,
        # never combining partial results across renderings or frames.
        for filter_suffix, layout in (('', 6), (',format=gray,negate', 11)):
            zoom = subprocess.run([
                'ffmpeg', '-v', 'error', '-i', 'pipe:0', '-vf',
                'crop=880:540:280:240,scale=iw*3:ih*3:flags=lanczos' + filter_suffix,
                '-frames:v', '1', '-f', 'image2pipe', '-vcodec', 'ppm', 'pipe:1',
            ], input=frame, capture_output=True, check=True, timeout=15)
            rows = [(word, 280 + x // 3, 240 + y // 3)
                    for word, x, y in words(zoom.stdout, layout=layout, languages='eng')]
            if predicate(rows):
                return rows
    return first_boot_words(frame, predicate)


def probe_terminal(vm):
    prompt = vm.wait('interactive terminal prompt', terminal_prompt, 120,
                     reader=lambda frame: terminal_words(frame, terminal_prompt))
    vm.click(*terminal_prompt(prompt))
    vm.type_text('whoami')
    vm.key('ret')
    # On a slow guest, don't start the next command until the first has
    # actually executed and its result is visible in the terminal itself.
    vm.wait('installed user', terminal_account, 45,
            reader=lambda frame: terminal_words(frame, terminal_account))
    vm.type_text('lsblk')
    vm.key('ret')
    vm.wait('installed user and virtio root', installed_user_and_disk, 45,
            reader=lambda frame: terminal_words(frame, installed_user_and_disk))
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
        try:
            vm.wait('native compositor session', native_session, 20,
                    reader=lambda frame: terminal_words(frame, native_session))
        except TimeoutError:
            continue
        return
    raise RuntimeError('Native compositor not confirmed on first boot')


def first_boot(vm, password):
    def observe(label, predicate, timeout):
        return vm.wait(label, predicate, timeout,
                       reader=lambda frame: first_boot_words(frame, predicate))

    login = observe('GDM on the installed disk', has(ACCOUNT), 480)
    vm.click(*find(login, ACCOUNT))
    observe('password prompt', lambda rows: find(rows, 'contrasena') or find(rows, 'password'), 50)
    vm.type_text(password)
    vm.key('ret')
    time.sleep(7)
    vm.record(8)
    # Under software emulation GDM may still own the keyboard after the
    # initial recording. Wait for a visible Shell before issuing the shortcut.
    observe('installed desktop panel', desktop_panel, 180)
    # Verify the active session from a terminal launched by its own shortcut.
    vm.key('meta_l', 'ret')
    probe_terminal(vm)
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
