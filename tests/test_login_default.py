"""Exercise the installed seat selector with a private filesystem fixture."""
from pathlib import Path
import subprocess
import tempfile
import unittest

SOURCE = Path(__file__).resolve().parents[1] / "compositor/data/login/generator"


class DefaultSeatTests(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.root = Path(work.name)
        self.early = self.root / "early"
        self.early.mkdir()
        self.result = self.early / "display-manager.service"
        self.alias = self.root / "etc/systemd/system/display-manager.service"
        self.alias.parent.mkdir(parents=True)
        self.units = self.root / "usr/lib/systemd/system"
        self.alias.symlink_to(self.units / "gdm.service")
        self.paths = ("etc/nodalix-release", "usr/lib/nodalix/login/greetd",
                      "usr/lib/nodalix/login/start-greeter", "usr/bin/sway",
                      "usr/lib/nodalix/shell/nodalix-login",
                      "usr/lib/systemd/system/nodalix-login.service")
        for path in (*self.paths, "proc/cmdline", "usr/lib/systemd/system/gdm.service"):
            self.make_file(path)
        # Keep test-only redirection out of the system generator.
        source = SOURCE.read_text()
        for directory in ("etc", "usr", "run", "proc"):
            source = source.replace(f"/{directory}/", f"{self.root}/{directory}/")
        self.script = self.root / "generator"
        self.script.write_text(source)

    def make_file(self, name):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.touch()
        path.chmod(0o755)
        return path

    def generate(self):
        before = self.alias.readlink()
        subprocess.run(["/bin/sh", self.script, self.root, self.early, self.root], check=True)
        self.assertEqual(self.alias.readlink(), before)

    def test_native_default_is_transient_and_uses_whole_kernel_arguments(self):
        (self.root / "proc/cmdline").write_text("root=/dev/vda nodalix.gdm=10 quiet\n")
        self.generate()
        self.assertEqual(self.result.readlink(), self.units / "nodalix-login.service")

    def test_recovery_live_custom_and_incomplete_installations(self):
        for name in ("run/archiso", "etc/nodalix/use-gdm"):
            with self.subTest(name=name):
                path = self.make_file(name)
                self.generate()
                self.assertFalse(self.result.is_symlink())
                path.unlink()
        for name in self.paths:
            with self.subTest(missing=name):
                (self.root / name).unlink()
                self.generate()
                self.assertFalse(self.result.is_symlink())
                self.make_file(name)
        (self.root / "proc/cmdline").write_text("quiet nodalix.gdm=1\n")
        self.generate()
        self.assertFalse(self.result.is_symlink())
        (self.root / "proc/cmdline").write_text("")
        self.alias.unlink()
        self.alias.symlink_to(self.make_file("usr/lib/systemd/system/custom.service"))
        self.generate()
        self.assertFalse(self.result.is_symlink())
