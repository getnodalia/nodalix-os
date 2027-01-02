#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Record a real Linux seat. Inject display input only through QMP."""
import json
import os
from pathlib import Path
import selectors
import subprocess
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from qa_install_iso import Movie, VM, words


class Seat(VM):
    def __init__(self, directory, movie, evidence):
        self.directory = directory
        self.movie = movie
        self.frame = directory / "screen.ppm"
        self.evidence = evidence
        self.serial = directory / "serial.log"
        self.events = []
        self.pending = b""
        self.selector = selectors.DefaultSelector()
        self.state = set()
        self.diagnostic = ""
        kvm = os.access("/dev/kvm", os.R_OK | os.W_OK)
        self.proc = subprocess.Popen([
            "qemu-system-x86_64", "-nodefaults", "-no-user-config", "-no-reboot",
            "-accel", "kvm" if kvm else "tcg", "-cpu", "host" if kvm else "max",
            "-smp", "2", "-m", "4608", "-display", "none", "-qmp", "stdio",
            "-device", "virtio-vga,xres=1440,yres=900", "-device", "qemu-xhci",
            "-device", "usb-kbd", "-device", "usb-tablet", "-nic", "none", "-serial", "file:serial.log",
            "-kernel", "kernel", "-initrd", "initrd",
            "-append", "root=/dev/vda rw console=tty0 console=ttyS0 loglevel=3 systemd.firstboot=no systemd.mask=serial-getty@ttyS0.service",
            "-drive", "file=disk.raw,format=raw,if=virtio",
        ], cwd=directory, stdin=subprocess.PIPE, stdout=subprocess.PIPE, bufsize=0)
        self.selector.register(self.proc.stdout, selectors.EVENT_READ)

    def status(self):
        log = self.serial.read_text(errors="replace") if self.serial.exists() else ""
        if "SEAT FOREIGN" in log:
            raise RuntimeError("Unexpected session manager")
        lines = [line.partition("SEAT STATE")[2] for line in log.splitlines() if "SEAT STATE" in line]
        if "SEAT NO_GDM" not in log or not lines:
            return set()
        return set(lines[-1].split())

    def stage(self, name, require, exclude="", timeout=55, hold=2):
        end = time.monotonic() + timeout
        print("Checking", name, flush=True)
        while time.monotonic() < end:
            state = self.status()
            if set(require.split()) <= state and not state.intersection(exclude.split()):
                if state != self.state:
                    print("Seat", sorted(state), flush=True)
                self.state = state
                self.events.append({"step": name, "state": sorted(state)})
                self.record(hold)
                self.sample(8)
                return
            if name == "terminal" and "NATIVE" in state and time.monotonic() > end - timeout + 8:
                # A missed first key can occur while input seats settle.
                # Retry only once and never send a command into a window.
                self.key("meta_l", "ret")
                timeout = 0
            time.sleep(.4)
        raise TimeoutError(f"{name}, last state {sorted(self.status())}")

    def readings(self, frame, name):
        # The error outline can make Tesseract treat the entire card as
        # artwork. Examine a larger greyscale crop too. Keep the unmodified
        # framebuffer for the recording.
        yield frame, 11
        yield frame, 6
        region = "crop=iw/2:ih/2:(iw-ow)/2:(ih-oh)/2"
        if name in ("custom desktop", "second desktop"):
            region = "crop=iw:ih*2/3:0:0"
        enlarged = subprocess.run(
            ["ffmpeg", "-v", "error", "-f", "image2pipe", "-vcodec", "ppm", "-i", "-",
             "-vf", region + ",format=gray,scale=iw*2:ih*2:flags=lanczos", "-frames:v", "1",
             "-f", "image2pipe", "-vcodec", "ppm", "-"],
            input=frame, capture_output=True, check=True, timeout=12).stdout
        yield enlarged, 11
        yield enlarged, 6

    def visible(self, name, terms, timeout=40):
        end = time.monotonic() + timeout
        while time.monotonic() < end:
            frame = self.sample()
            found = ""
            for region, layout in self.readings(frame, name):
                found += " " + "".join(w for w, _, _ in words(region, layout=layout))
                if any(term in found for term in terms):
                    print("Visible", name, flush=True)
                    self.events.append({"visible": name})
                    self.movie.add(frame, 7)
                    return
            time.sleep(.6)
        labels = ("usuario", "cuenta", "contrasena", "marina", "login", "nodalix", "servicio",
                  "sesion", "acceso", "rechazado", "desbloquear", "utc", "pausa", "gaming",
                  "estudio", "conectar", "volver", "wayland", "comprobando", "cancelar")
        print("Visible labels", [word for word in labels if word in found], flush=True)
        raise TimeoutError(name)

    def challenge(self, *, retry=False):
        if not retry:
            self.visible("Nodalix Login", ("usuario", "escribetu", "nombrede"))
        self.type_text("marina", interval=.12)
        if retry:
            # After a visible refusal, prove that the account is editable by
            # reading back its actual new contents, not an empty placeholder.
            self.visible("fresh account after refusal", ("marina",))
        self.sample(5)
        self.key("ret")
        self.visible("PAM challenge", ("contrasena", "password", "cancelar", "marinanodalix"))
        if "GREETER" not in self.status():
            raise RuntimeError("Lost greeter before input")

    def dock_pixels(self):
        # The active-dock setting can be right while the first frame still
        # shows global pins. Compare the rendered icons, not just dconf.
        frame = self.sample()
        width, height = self.size
        pixels = frame.split(b"\n", 3)[3]
        if len(pixels) != width * height * 3 or width < 500 or height < 300:
            raise RuntimeError("Unexpected framebuffer for dock comparison")
        left = width // 2 - 200
        return b"".join(pixels[3 * (row * width + left):3 * (row * width + left + 400)]
                        for row in range(height - 70, height - 8))

    def verify_docks(self, first, gaming):
        restored = self.dock_pixels()

        def difference(a, b):
            return sum(abs(x - y) for x, y in zip(a, b, strict=True)) / len(a)

        undo = difference(first, restored)
        change = min(difference(first, gaming), difference(gaming, restored))
        print(f"Dock pixel differences: return {undo:.2f}, change {change:.2f}", flush=True)
        if change <= 3 or undo >= change / 3:
            raise RuntimeError("Initial and restored study docks must match and differ from Gaming")
        self.events.append({"dock_difference": round(change, 2), "restored_difference": round(undo, 2)})

    def exercise(self, password):
        self.stage("native greeter", "GREETER BROKER", "NATIVE", timeout=110)
        self.challenge()
        self.key("esc")
        self.visible("cancellation", ("usuario", "escribetu", "nombrede"))
        self.challenge()
        self.type_text("incorrecta", interval=.09)
        self.sample(5)
        self.key("ret")
        self.visible("refused password", ("rechazado", "intentarlo"))
        self.stage("no session on rejection", "GREETER BROKER", "NATIVE", hold=.5)
        self.challenge(retry=True)
        self.type_text(password, interval=.12)
        self.sample(5)
        self.key("ret")
        desktop = "NATIVE PAM DOCK PANEL WIDGETS SYSTEM_PATH"
        self.stage("Estudio", desktop + " MODE4", "GREETER", timeout=95, hold=4)
        self.visible("custom desktop", ("estudio",))
        first = self.dock_pixels()
        self.sample(16)
        # A window on the first desktop makes the trailing empty desktop available.
        self.key("meta_l", "ret")
        self.stage("terminal", "TERMINAL PAM MODE4")
        # Show a live, filtered surface over the terminal as well as the
        # wallpaper-only surfaces. No query or command is submitted.
        self.key("meta_l", "spc")
        self.record(1.3)
        self.sample(12)
        self.key("esc")
        self.record(.7)
        self.key("meta_l", "2")
        self.record(1.3)
        self.stage("Gaming", desktop + " MODE5", "GREETER", hold=3)
        self.visible("second desktop", ("gaming",))
        gaming = self.dock_pixels()
        self.sample(16)
        self.key("meta_l", "1")
        self.record(1.)
        self.stage("restored favorites", desktop + " MODE4")
        self.key("alt", "f4")
        self.stage("workspace restored", "PAM MODE4", "TERMINAL", hold=2)
        self.verify_docks(first, gaming)
        self.key("meta_l", "l")
        self.stage("screen locked", "LOCK NATIVE", hold=2)
        self.visible("custom lock screen", ("utc", "pausa", "desbloquear"))
        self.sample(16)
        self.type_text(password, interval=.12)
        self.sample(4)
        self.key("ret")
        self.stage("unlocked", desktop + " MODE4", "LOCK GREETER", hold=3)
        self.key("meta_l", "shift", "e")
        self.stage("logout", "GREETER BROKER", "NATIVE PAM", timeout=65, hold=3)
        self.visible("greeter after logout", ("usuario", "escribetu", "nombrede"))
        self.sample(14)

    def report(self, passed):
        data = {"verified": passed, "account": "marina", "events": self.events}
        (self.evidence / "verification.json").write_text(json.dumps(data, indent=2) + "\n")
        if self.serial.exists():
            rows = self.serial.read_text(errors="replace").splitlines()
            for line in [line for line in rows if "SEAT " in line][-110:]:
                print(line[:280], flush=True)
        if self.frame.exists():
            subprocess.run(["ffmpeg", "-v", "error", "-i", str(self.frame),
                            "-frames:v", "1", str(self.evidence / "last.png")], check=True)


def main():
    directory, evidence = map(Path, sys.argv[1:])
    evidence.mkdir(parents=True, exist_ok=False)
    password = (directory / "credential").read_text().strip()
    (directory / "credential").unlink()
    movie = Movie(evidence / "Nodalix-Login-QEMU.mp4")
    seat = Seat(directory, movie, evidence)
    passed = False
    try:
        with seat:
            try:
                seat.exercise(password)
                passed = True
            finally:
                if not passed and seat.proc.poll() is None:
                    seat.sample(8)
    finally:
        seat.report(passed)
        movie.close()
    print("NODALIX_NATIVE_SEAT_PASS", flush=True)


if __name__ == "__main__":
    main()
