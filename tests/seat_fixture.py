"""Stand-ins for Arch's broker and PAM when packaging on an Ubuntu test host."""
from pathlib import Path
import shutil


def stage_seat(root):
    data = Path(__file__).resolve().parents[1] / "compositor/data/login"
    for src, name, mode in (
        ("start-greeter", "usr/lib/nodalix/login/start-greeter", 0o755),
        ("generator", "usr/lib/systemd/system-generators/nodalix-login", 0o755),
        ("sysusers.conf", "usr/lib/sysusers.d/nodalix-login.conf", 0o644),
        ("tmpfiles.conf", "usr/lib/tmpfiles.d/nodalix-login.conf", 0o644),
    ):
        target = root / name
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(data / src, target)
        target.chmod(mode)
    for name in ("usr/lib/nodalix/login/greetd", "usr/lib/nodalix/login/broker-version",
                 "usr/lib/pam.d/greetd"):
        target = root / name
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text("test fixture " + name)
        target.chmod(0o755 if name.endswith("/login/greetd") else 0o644)
