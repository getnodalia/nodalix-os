"""Vendor programs from a signed apt repository, served from memory."""

import gzip
import hashlib
import io
import json
import shutil
import subprocess
import tarfile

import pytest

from nxpm import aptrepo
from nxpm.applications import applications_dir, desktop_path, load_catalog
from nxpm.backends.appimage import AppImageBackend
from nxpm.backends.vendor import VendorBackend, load_entries
from nxpm.errors import NxpmError
from nxpm.model import parse_package_id

from test_nodalia import Body

pytestmark = pytest.mark.skipif(shutil.which("gpg") is None, reason="needs gpg")

URL = "https://vendor.example/apt/stable"
KEY_URL = "https://vendor.example/key.asc"
DESKTOP = """[Desktop Entry]
Name=Claude
Exec=claude-desktop %U
Icon=claude-desktop
MimeType=x-scheme-handler/claude;x-scheme-handler/https;text/html;
StartupWMClass=Claude
[Desktop Action new]
Name=Not the app name
Exec=claude-desktop --new
"""


class Signer:
    """A vendor's key in a keyring of its own."""

    def __init__(self, home):
        self.home = home
        home.mkdir(mode=0o700)
        self._gpg(
            "--quick-generate-key", "--passphrase", "", "Vendor <vendor@example.org>", "ed25519", "sign", "never"
        )
        listed = self._gpg("--with-colons", "--fingerprint", "--list-keys").decode()
        self.fingerprint = next(line.split(":")[9] for line in listed.splitlines() if line.startswith("fpr:"))
        self.public = self._gpg("--armor", "--export")

    def _gpg(self, *args, data=None):
        done = subprocess.run(
            ["gpg", "--homedir", str(self.home), "--batch", "--pinentry-mode", "loopback", *args],
            input=data,
            capture_output=True,
            check=True,
        )
        return done.stdout

    def sign(self, text: str) -> bytes:
        return self._gpg("--passphrase", "", "--armor", "--detach-sign", data=text.encode())


@pytest.fixture(scope="module")
def signer(tmp_path_factory):
    home = tmp_path_factory.mktemp("gpg") / "home"
    made = Signer(home)
    yield made
    subprocess.run(["gpgconf", "--homedir", str(home), "--kill", "all"], check=False, capture_output=True)


def tar_bytes(files: dict, links: dict) -> bytes:
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w:xz") as archive:
        for name, (content, mode) in files.items():
            member = tarfile.TarInfo(f"./{name}")
            member.size = len(content)
            member.mode = mode
            archive.addfile(member, io.BytesIO(content))
        for name, target in links.items():
            member = tarfile.TarInfo(f"./{name}")
            member.type = tarfile.SYMTYPE
            member.linkname = target
            archive.addfile(member)
    return buffer.getvalue()


def ar_bytes(members: dict) -> bytes:
    out = b"!<arch>\n"
    for name, payload in members.items():
        header = f"{name:<16}{0:<12}{0:<6}{0:<6}{'100644':<8}{len(payload):<10}`\n".encode()
        out += header + payload + (b"\n" if len(payload) % 2 else b"")
    return out


def deb(version: str, extra_links=None, extra_files=None) -> bytes:
    program = f"#!/bin/sh\necho {version}\n".encode()
    data = tar_bytes(
        {
            "usr/lib/claude-desktop/claude-desktop": (program, 0o4755),
            "usr/share/applications/claude-desktop.desktop": (DESKTOP.encode(), 0o644),
            "usr/share/icons/hicolor/48x48/apps/claude-desktop.png": (b"small", 0o644),
            "usr/share/icons/hicolor/256x256/apps/claude-desktop.png": (b"large", 0o644),
            **(extra_files or {}),
        },
        {"usr/bin/claude-desktop": "/usr/lib/claude-desktop/claude-desktop", **(extra_links or {})},
    )
    return ar_bytes({"debian-binary": b"2.0\n", "control.tar.xz": b"", "data.tar.xz": data})


class Vendor:
    """The repository's files by URL; tests change them to play an attacker."""

    def __init__(self, signer, versions=("1.0.0",), header="", files=None):
        self.signer = signer
        self.extra = files
        self.header = header
        self.files = {KEY_URL: signer.public}
        self.publish(versions)

    def publish(self, versions):
        stanzas = []
        for version in versions:
            package = deb(version, extra_files=self.extra)
            name = f"pool/main/c/claude-desktop/claude-desktop_{version}_amd64.deb"
            self.files[f"{URL}/{name}"] = package
            stanzas.append(
                f"Package: claude-desktop\nVersion: {version}\nFilename: {name}\n"
                f"Size: {len(package)}\nSHA256: {hashlib.sha256(package).hexdigest()}\n"
                "Description: Claude\n a long line\n"
            )
        index = "\n".join(stanzas).encode()
        packed = gzip.compress(index)
        self.files[f"{URL}/dists/stable/main/binary-amd64/Packages.gz"] = packed
        release = (
            f"Origin: Vendor\nSuite: stable\n{self.header}SHA256:\n"
            f" {hashlib.sha256(packed).hexdigest()} {len(packed)} main/binary-amd64/Packages.gz\n"
        )
        self.files[f"{URL}/dists/stable/Release"] = release.encode()
        self.files[f"{URL}/dists/stable/Release.gpg"] = self.signer.sign(release)

    def open(self, request, timeout=30):
        url = request.full_url
        if url not in self.files:
            raise OSError("404")
        return Body(self.files[url])


@pytest.fixture
def catalog(tmp_path, signer, monkeypatch):
    monkeypatch.setenv("NXPM_APPLICATIONS_DIR", str(tmp_path / "Applications"))
    monkeypatch.setenv("XDG_STATE_HOME", str(tmp_path / "state"))
    monkeypatch.setenv("XDG_DATA_HOME", str(tmp_path / "data"))
    path = tmp_path / "vendor-apps.json"
    path.write_text(
        json.dumps(
            {
                "apps": [
                    {
                        "id": "claude",
                        "name": "Claude",
                        "vendor": "Anthropic",
                        "apt": {
                            "url": URL,
                            "key": KEY_URL,
                            "fingerprint": signer.fingerprint,
                            "package": "claude-desktop",
                        },
                    }
                ]
            }
        )
    )
    return path


def backend(catalog, vendor, clock=None):
    return VendorBackend(catalog=catalog, opener=vendor, clock=clock or (lambda: 0.0))


def quiet(_progress, _message):
    pass


def test_install_unpacks_and_keeps_the_vendor_menu_entry(catalog, signer):
    store = backend(catalog, Vendor(signer))
    store.apply("vendor:claude", "install", quiet)

    current = applications_dir() / "vendor" / "claude" / "current"
    program = current / "usr" / "lib" / "claude-desktop" / "claude-desktop"
    assert program.read_text().endswith("echo 1.0.0\n")
    assert program.stat().st_mode & 0o7000 == 0, "no setuid bit survives"
    # The vendor's absolute link now points inside the unpacked package.
    link = current / "usr" / "bin" / "claude-desktop"
    assert link.resolve() == program.resolve()

    entry = desktop_path("vendor-claude").read_text()
    assert f'Exec="{current}/usr/lib/claude-desktop/claude-desktop" %U' in entry
    assert "MimeType=x-scheme-handler/claude;\n" in entry, "never offers to be the web browser"
    assert f"Icon={current}/usr/share/icons/hicolor/256x256/apps/claude-desktop.png" in entry
    assert "Not the app name" not in entry

    package = store.list_catalog()[0]
    assert (package.installed, package.version, package.update) == (True, "1.0.0", False)
    assert parse_package_id(package.id) == ("vendor", "claude")
    # It belongs to this source only.
    assert AppImageBackend().list_installed() == []


def test_update_takes_the_newest_and_never_goes_back(catalog, signer):
    vendor = Vendor(signer)
    now = [0.0]
    store = backend(catalog, vendor, lambda: now[0])
    store.apply("vendor:claude", "install", quiet)

    vendor.publish(["1.0.0", "1.2.0", "1.10.0"])
    now[0] += 7200
    assert [p.available_version for p in store.list_updates()] == ["1.10.0"]
    store.apply("vendor:claude", "update", quiet)
    home = applications_dir() / "vendor" / "claude"
    assert load_catalog()["apps"]["vendor-claude"]["version"] == "1.10.0"
    assert (home / "current").resolve().name == "v-1.10.0"

    vendor.publish(["1.3.0"])
    now[0] += 7200
    assert store.list_updates() == []
    store.apply("vendor:claude", "update", quiet)
    assert load_catalog()["apps"]["vendor-claude"]["version"] == "1.10.0"
    # The one before the current is kept for a program still running; older ones go.
    assert sorted(p.name for p in home.iterdir() if p.is_dir() and not p.is_symlink()) == ["v-1.0.0", "v-1.10.0"]


def test_remove_deletes_the_program_and_its_entry(catalog, signer):
    store = backend(catalog, Vendor(signer))
    store.apply("vendor:claude", "install", quiet)
    store.apply("vendor:claude", "remove", quiet)
    assert not (applications_dir() / "vendor" / "claude").exists()
    assert not desktop_path("vendor-claude").exists()
    assert load_catalog()["apps"] == {}
    with pytest.raises(NxpmError):
        store.apply("vendor:claude", "remove", quiet)


@pytest.mark.parametrize("tamper", ["package", "index", "release", "wrong-key"])
def test_anything_tampered_with_is_refused(catalog, signer, tmp_path, tamper):
    vendor = Vendor(signer)
    if tamper == "package":
        name = next(url for url in vendor.files if url.endswith(".deb"))
        vendor.files[name] = vendor.files[name][:-1] + b"x"
    elif tamper == "index":
        vendor.files[f"{URL}/dists/stable/main/binary-amd64/Packages.gz"] = gzip.compress(b"Package: claude-desktop\n")
    elif tamper == "release":
        path = f"{URL}/dists/stable/Release"
        vendor.files[path] = vendor.files[path].replace(b"Origin: Vendor", b"Origin: Vendur")
    else:
        other = Signer(tmp_path / "other")
        forged = Vendor(other)
        forged.files[KEY_URL] = other.public
        vendor = forged
    store = backend(catalog, vendor)
    with pytest.raises(NxpmError):
        store.apply("vendor:claude", "install", quiet)
    assert not desktop_path("vendor-claude").exists()
    assert load_catalog()["apps"] == {}
    home = applications_dir() / "vendor" / "claude"
    assert not home.exists() or list(home.iterdir()) == []


@pytest.mark.parametrize(
    ("until", "installs"),
    [("Thu, 21 Jan 2100 23:16:44 UTC", True), ("Tue, 21 Jan 2020 23:16:44 UTC", False), ("soon", False)],
)
def test_a_release_past_its_date_is_refused(catalog, signer, until, installs):
    store = backend(catalog, Vendor(signer, header=f"Valid-Until: {until}\n"))
    if installs:
        store.apply("vendor:claude", "install", quiet)
        assert desktop_path("vendor-claude").exists()
    else:
        with pytest.raises(NxpmError):
            store.apply("vendor:claude", "install", quiet)
        assert load_catalog()["apps"] == {}


def test_a_hidden_link_handler_keeps_its_arguments(catalog, signer):
    handler = (
        "[Desktop Entry]\nName=Claude Links\nNoDisplay=true\n"
        "Exec=/usr/lib/claude-desktop/claude-desktop --open-url %U\n"
        "MimeType=x-scheme-handler/claude-cb;x-scheme-handler/https;\n"
    )
    # Sorted before the program's own entry, so it must not be taken for it.
    files = {"usr/share/applications/a-handler.desktop": (handler.encode(), 0o644)}
    store = backend(catalog, Vendor(signer, files=files))
    store.apply("vendor:claude", "install", quiet)

    current = applications_dir() / "vendor" / "claude" / "current"
    assert "Name=Claude\n" in desktop_path("vendor-claude").read_text()
    links = desktop_path("vendor-claude-links").read_text()
    assert f'Exec="{current}/usr/lib/claude-desktop/claude-desktop" --open-url %U\n' in links
    assert "MimeType=x-scheme-handler/claude-cb;\n" in links and "NoDisplay=true" in links

    store.apply("vendor:claude", "remove", quiet)
    assert not desktop_path("vendor-claude-links").exists()


@pytest.fixture
def terminal_program(catalog, tmp_path, monkeypatch):
    monkeypatch.setenv("HOME", str(tmp_path / "home"))
    data = json.loads(catalog.read_text())
    data["apps"][0].update(command="claude", env={"DISABLE_UPDATES": "1 $(false)"})
    catalog.write_text(json.dumps(data))
    return tmp_path / "home" / ".local" / "bin" / "claude"


def test_a_terminal_program_gets_a_command_instead_of_a_menu_entry(catalog, signer, terminal_program):
    store = backend(catalog, Vendor(signer))
    store.apply("vendor:claude", "install", quiet)

    assert not desktop_path("vendor-claude").exists()
    assert subprocess.run([str(terminal_program)], capture_output=True, text=True, check=True).stdout == "1.0.0\n"
    assert "export DISABLE_UPDATES='1 $(false)'" in terminal_program.read_text()
    assert store.list_catalog()[0].kind == "tool"

    store.apply("vendor:claude", "remove", quiet)
    assert not terminal_program.exists()


def test_a_command_that_is_someone_elses_is_left_alone(catalog, signer, terminal_program):
    terminal_program.parent.mkdir(parents=True)
    terminal_program.write_text("#!/bin/sh\necho mine\n")
    store = backend(catalog, Vendor(signer))
    with pytest.raises(NxpmError, match="left alone"):
        store.apply("vendor:claude", "install", quiet)
    assert terminal_program.read_text() == "#!/bin/sh\necho mine\n"
    assert not store.list_catalog()[0].installed


def test_removing_keeps_a_command_the_user_replaced(catalog, signer, terminal_program):
    store = backend(catalog, Vendor(signer))
    store.apply("vendor:claude", "install", quiet)
    terminal_program.write_text("#!/bin/sh\necho mine\n")
    store.apply("vendor:claude", "remove", quiet)
    assert terminal_program.exists()


def test_catalogue_rejects_entries_without_a_pinned_key_or_https(tmp_path):
    good = {
        "id": "claude",
        "apt": {"url": URL, "key": KEY_URL, "fingerprint": "A" * 40, "package": "claude-desktop"},
    }
    rows = [
        good,
        {**good, "id": "plain", "apt": {**good["apt"], "url": "http://vendor.example"}},
        {**good, "id": "nokey", "apt": {**good["apt"], "fingerprint": ""}},
        {**good, "id": "escape", "program": "usr/../../bin/sh"},
        {**good, "id": "command-path", "command": "../claude"},
        {**good, "id": "env-name", "env": {"X=1; rm": "1"}},
        {"id": "noapt"},
    ]
    path = tmp_path / "c.json"
    path.write_text(json.dumps({"apps": rows}))
    assert list(load_entries(path)) == ["claude"]


def test_the_shipped_catalogue_is_read():
    from pathlib import Path

    shipped = Path(__file__).resolve().parents[1] / "share" / "vendor-apps.json"
    rows = json.loads(shipped.read_text())["apps"]
    assert list(load_entries(shipped)) == [row["id"] for row in rows]


@pytest.mark.parametrize(
    "older, newer",
    [("1.0.0", "1.0.1"), ("1.9", "1.10"), ("1.0~rc1", "1.0"), ("1.0", "1.0-1"), ("2.0", "1:0.1"), ("1.0a", "1.0+b")],
)
def test_debian_version_order(older, newer):
    assert aptrepo.compare_versions(older, newer) < 0
    assert aptrepo.compare_versions(newer, older) > 0
    assert aptrepo.compare_versions(newer, newer) == 0
