import hashlib
import json
import threading
import time
import urllib.error
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import pytest

from nxpm.applications import applications_dir, load_catalog
from nxpm.backends.nodalia import NodaliaBackend, load_entries, release_version
from nxpm.backends import nodalia as nodalia_module
from nxpm.config import load_config
from nxpm.engine import Engine
from nxpm.errors import NxpmError
from nxpm.model import parse_package_id

from test_applications import elf_with_update

APPIMAGE = elf_with_update("gh-releases-zsync|a|b|latest|X-*.AppImage.zsync")
DIGEST = hashlib.sha256(APPIMAGE).hexdigest()


class Body:
    def __init__(self, payload: bytes):
        self.payload = payload
        self.position = 0
        self.headers = {"Content-Length": str(len(payload))}

    def read(self, amount=-1):
        if self.position >= len(self.payload):
            return b""
        if amount is None or amount < 0:
            amount = len(self.payload) - self.position
        chunk = self.payload[self.position : self.position + amount]
        self.position += len(chunk)
        return chunk

    def __enter__(self):
        return self

    def __exit__(self, *_args):
        return False


class Opener:
    """A GitHub that publishes one release; ``sums`` and ``image`` can be swapped."""

    def __init__(self, tag="v0.3.0", image=APPIMAGE, sums=None, with_sums=True):
        self.tag = tag
        self.image = image
        self.sums = sums if sums is not None else f"{DIGEST}  Brujula-0.3.0-x86_64.AppImage\n".encode()
        self.with_sums = with_sums
        self.calls = []

    def open(self, request, timeout=30):
        url = request.full_url
        self.calls.append(url)
        if "api.github.com" in url:
            assets = [
                {
                    "name": "Brujula-0.3.0-x86_64.AppImage",
                    "size": len(self.image),
                    "browser_download_url": "https://github.com/getnodalia/brujula/releases/download/v0.3.0/Brujula-0.3.0-x86_64.AppImage",
                },
                {
                    "name": "Source.tar.gz",
                    "browser_download_url": "https://github.com/getnodalia/brujula/releases/download/v0.3.0/Source.tar.gz",
                },
            ]
            if self.with_sums:
                assets.append(
                    {
                        "name": "SHA256SUMS",
                        "browser_download_url": "https://github.com/getnodalia/brujula/releases/download/v0.3.0/SHA256SUMS",
                    }
                )
            return Body(json.dumps({"tag_name": self.tag, "assets": assets}).encode())
        if url.endswith("SHA256SUMS"):
            return Body(self.sums)
        return Body(self.image)


@pytest.fixture
def home(monkeypatch, tmp_path):
    monkeypatch.setenv("NXPM_APPLICATIONS_DIR", str(tmp_path / "Applications"))
    monkeypatch.setenv("XDG_STATE_HOME", str(tmp_path / "state"))
    monkeypatch.setenv("XDG_DATA_HOME", str(tmp_path / "data"))
    monkeypatch.setenv("NXPM_NODALIX_APPS_ROOT", str(tmp_path / "opt"))
    return tmp_path


@pytest.fixture
def catalog(home):
    path = home / "nodalia-apps.json"
    path.write_text(
        json.dumps(
            {
                "apps": [
                    {
                        "id": "brujula",
                        "name": "Brújula",
                        "summary": "Navegador",
                        "repo": "getnodalia/brujula",
                        "asset": "Brujula-*-x86_64.AppImage",
                        "checksums": "SHA256SUMS",
                        "icon": "dev.danielmiguelt.Brujula",
                    },
                    {
                        "id": "vinilo",
                        "name": "Vinilo",
                        "summary": "Música",
                        "kind": "nodalix-apps",
                        "manager": "vinilo",
                        "repo": "getnodalia/vinilo",
                    },
                    {"id": "Bad Slug", "repo": "x/y", "asset": "a.AppImage"},
                    {"id": "noasset", "repo": "x/y", "asset": "a.zip"},
                    {"id": "badrepo", "repo": "../etc", "asset": "a.AppImage"},
                    {"id": "badkind", "repo": "x/y", "kind": "shell", "asset": "a.AppImage"},
                ]
            }
        ),
        encoding="utf-8",
    )
    return path


def run(backend, package_id, operation):
    messages = []
    backend.apply(package_id, operation, lambda progress, message: messages.append(message))
    return messages


def test_shipped_catalogue_is_well_formed():
    shipped = Path(__file__).resolve().parents[1] / "share" / "nodalia-apps.json"
    data = json.loads(shipped.read_text(encoding="utf-8"))
    assert len(load_entries(shipped)) == len(data["apps"])


def test_ids_and_versions():
    assert parse_package_id("nodalia:brujula") == ("nodalia", "brujula")
    for bad in ("nodalia:Bad", "nodalia:../x", "nodalia:"):
        with pytest.raises(NxpmError):
            parse_package_id(bad)
    assert release_version("v0.3.0") == "0.3.0"
    assert release_version("2024.1") == "2024.1"


def test_malformed_entries_are_dropped(catalog):
    assert sorted(load_entries(catalog)) == ["brujula", "vinilo"]


def test_install_downloads_checks_and_registers_the_app(home, catalog):
    opener = Opener()
    backend = NodaliaBackend(catalog, opener)
    assert [p.id for p in backend.search("navegador")] == ["nodalia:brujula"]
    assert backend.list_installed() == []
    run(backend, "nodalia:brujula", "install")
    stored = applications_dir() / "brujula.AppImage"
    assert stored.read_bytes() == APPIMAGE
    assert stored.stat().st_mode & 0o111
    assert not (applications_dir() / "brujula.AppImage.partial").exists()
    menu = (home / "data" / "applications" / "os.nodalix.nxpm.brujula.desktop").read_text(encoding="utf-8")
    assert f'Exec="{stored}"' in menu
    assert "Icon=dev.danielmiguelt.Brujula" in menu
    record = load_catalog()["apps"]["brujula"]
    assert record["origin"] == "nodalia" and record["version"] == "0.3.0"
    (package,) = backend.list_installed()
    assert package.installed and package.version == "0.3.0" and package.update is False
    with pytest.raises(NxpmError):
        run(backend, "nodalia:brujula", "install")


def test_a_wrong_checksum_installs_nothing(home, catalog):
    backend = NodaliaBackend(catalog, Opener(sums=f"{'0' * 64}  Brujula-0.3.0-x86_64.AppImage\n".encode()))
    with pytest.raises(NxpmError) as error:
        run(backend, "nodalia:brujula", "install")
    assert "SHA-256" in error.value.message
    assert not list(applications_dir().iterdir())
    assert "brujula" not in load_catalog()["apps"]


def test_a_missing_checksum_file_installs_nothing(home, catalog):
    backend = NodaliaBackend(catalog, Opener(with_sums=False))
    with pytest.raises(NxpmError):
        run(backend, "nodalia:brujula", "install")
    assert not list(applications_dir().iterdir())


def test_a_file_that_is_not_an_appimage_is_refused(home, catalog):
    junk = b"not an appimage"
    sums = f"{hashlib.sha256(junk).hexdigest()}  Brujula-0.3.0-x86_64.AppImage\n".encode()
    backend = NodaliaBackend(catalog, Opener(image=junk, sums=sums))
    with pytest.raises(NxpmError):
        run(backend, "nodalia:brujula", "install")
    assert not list(applications_dir().iterdir())


def test_update_is_offered_when_the_release_is_newer_and_applies(home, catalog):
    backend = NodaliaBackend(catalog, Opener(tag="v0.3.0"))
    run(backend, "nodalia:brujula", "install")
    assert backend.list_updates() == []

    newer_image = elf_with_update("gh-releases-zsync|a|b|latest|Y-*.AppImage.zsync")
    newer = Opener(tag="v0.4.0", image=newer_image)
    newer.sums = f"{hashlib.sha256(newer_image).hexdigest()}  Brujula-0.3.0-x86_64.AppImage\n".encode()
    now = {"t": 10_000.0}
    backend = NodaliaBackend(catalog, newer, clock=lambda: now["t"])
    (update,) = backend.list_updates()
    assert update.id == "nodalia:brujula" and update.update is True
    assert update.version == "0.3.0" and update.available_version == "0.4.0"
    run(backend, "nodalia:brujula", "update")
    assert (applications_dir() / "brujula.AppImage").read_bytes() == newer_image
    assert load_catalog()["apps"]["brujula"]["version"] == "0.4.0"
    assert backend.list_updates() == []
    assert run(backend, "nodalia:brujula", "update") == ["Looking up the latest release", "Already up to date"]


def test_offline_update_check_is_quiet(home, catalog):
    run(NodaliaBackend(catalog, Opener()), "nodalia:brujula", "install")

    class Offline:
        def open(self, *_args, **_kwargs):
            raise OSError("no network")

    assert NodaliaBackend(catalog, Offline()).list_updates() == []
    with pytest.raises(NxpmError):
        run(NodaliaBackend(catalog, Offline()), "nodalia:brujula", "update")


def test_release_lookups_are_cached(home, catalog):
    opener = Opener()
    now = {"t": 0.0}
    backend = NodaliaBackend(catalog, opener, clock=lambda: now["t"])
    backend.details("nodalia:brujula")
    backend.details("nodalia:brujula")
    assert len([url for url in opener.calls if "api.github.com" in url]) == 1
    now["t"] = nodalia_module.CACHE_SECONDS + 1
    backend.details("nodalia:brujula")
    assert len([url for url in opener.calls if "api.github.com" in url]) == 2


def test_remove_deletes_the_file_and_the_menu_entry(home, catalog):
    backend = NodaliaBackend(catalog, Opener())
    run(backend, "nodalia:brujula", "install")
    run(backend, "nodalia:brujula", "remove")
    assert not list(applications_dir().iterdir())
    assert not (home / "data" / "applications" / "os.nodalix.nxpm.brujula.desktop").exists()
    assert "brujula" not in load_catalog()["apps"]
    with pytest.raises(NxpmError):
        run(backend, "nodalia:brujula", "remove")


def test_nodalia_apps_do_not_show_up_as_plain_appimages(home, catalog):
    from nxpm.backends.appimage import AppImageBackend

    run(NodaliaBackend(catalog, Opener()), "nodalia:brujula", "install")
    assert AppImageBackend().list_installed() == []


def test_a_managed_app_is_read_from_its_folder_and_updated_by_nodalix_apps(home, catalog, monkeypatch):
    backend = NodaliaBackend(catalog, Opener(tag="v1.2.0"))
    (vinilo,) = [p for p in backend.list_catalog() if p.id == "nodalia:vinilo"]
    assert vinilo.installed is False

    versions = home / "opt" / "vinilo" / "versions"
    (versions / "1.1.0").mkdir(parents=True)
    (versions / "1.1.0" / "version").write_text("1.1.0\n", encoding="utf-8")
    (home / "opt" / "vinilo" / "current").symlink_to(versions / "1.1.0")

    (update,) = backend.list_updates()
    assert update.id == "nodalia:vinilo" and update.version == "1.1.0" and update.available_version == "1.2.0"

    commands = []

    class Done:
        returncode = 0
        stdout = ""
        stderr = ""

    def fake_run(argv, **_kwargs):
        commands.append(argv)
        return Done()

    monkeypatch.setattr(nodalia_module.subprocess, "run", fake_run)
    run(backend, "nodalia:vinilo", "update")
    assert commands == [["nodalix-apps", "update", "vinilo"]]
    with pytest.raises(NxpmError) as removal:
        run(backend, "nodalia:vinilo", "remove")
    assert removal.value.code == "unsupported"
    with pytest.raises(NxpmError):
        run(backend, "nodalia:vinilo", "install")


def test_a_failing_nodalix_apps_reports_its_last_line(home, catalog, monkeypatch):
    backend = NodaliaBackend(catalog, Opener(tag="v1.2.0"))

    class Failed:
        returncode = 1
        stdout = ""
        stderr = "starting\nNo pude descargar la release\n"

    monkeypatch.setattr(nodalia_module.subprocess, "run", lambda *_a, **_k: Failed())
    with pytest.raises(NxpmError) as error:
        run(backend, "nodalia:vinilo", "install")
    assert error.value.message == "No pude descargar la release"


def test_the_engine_installs_and_lists_the_catalogue(home, catalog):
    engine = Engine(load_config(Path("/does/not/exist")), {"nodalia": NodaliaBackend(catalog, Opener())})
    assert [p.id for p in engine.list_catalog("nodalia")] == ["nodalia:brujula", "nodalia:vinilo"]
    record = engine.install("nodalia:brujula", "nodalia").record()
    assert record.package_id == "nodalia:brujula" and record.state == "succeeded"
    assert load_catalog()["apps"]["brujula"]["version"] == "0.3.0"
    with pytest.raises(NxpmError):
        engine.install("nodalia:brujula", "flatpak")
    with pytest.raises(NxpmError):
        engine.list_catalog("flatpak")


def test_a_checksum_file_can_sit_beside_each_appimage(home):
    path = home / "per-asset.json"
    path.write_text(
        json.dumps(
            {
                "apps": [
                    {
                        "id": "vortia",
                        "name": "Vortia",
                        "repo": "getnodalia/vortia",
                        "asset": "Vortia-*-linux-x86_64.AppImage",
                        "checksums": "{asset}.sha256",
                    }
                ]
            }
        ),
        encoding="utf-8",
    )
    name = "Vortia-0.7.0-linux-x86_64.AppImage"
    base = "https://github.com/getnodalia/vortia/releases/download/v0.7.0/"

    class Vortia:
        def __init__(self):
            self.calls = []

        def open(self, request, timeout=30):
            url = request.full_url
            self.calls.append(url)
            if "api.github.com" in url:
                assets = [
                    {"name": "Vortia-0.7.0-macos-arm64.dmg.sha256", "browser_download_url": base + "Vortia-0.7.0-macos-arm64.dmg.sha256"},
                    {"name": name, "size": len(APPIMAGE), "browser_download_url": base + name},
                    {"name": name + ".sha256", "browser_download_url": base + name + ".sha256"},
                ]
                return Body(json.dumps({"tag_name": "v0.7.0", "assets": assets}).encode())
            if url.endswith(".sha256"):
                return Body(f"{DIGEST}  {name}\n".encode())
            return Body(APPIMAGE)

    opener = Vortia()
    backend = NodaliaBackend(catalog=path, opener=opener)
    run(backend, "nodalia:vortia", "install")
    assert base + name + ".sha256" in opener.calls
    assert [p for p in backend.list_installed() if p.name == "Vortia"]


def test_native_brujula_is_not_offered_as_an_appimage(home, catalog, monkeypatch):
    monkeypatch.setattr(nodalia_module, "_native_brujula_present", lambda: True)
    backend = NodaliaBackend(catalog, Opener())
    assert "nodalia:brujula" not in [p.id for p in backend.list_catalog()]
    with pytest.raises(NxpmError) as error:
        run(backend, "nodalia:brujula", "install")
    assert "paquete nativo" in error.value.message
    assert not list(applications_dir().iterdir())


def test_existing_appimage_can_be_removed_but_not_updated_when_native_exists(home, catalog, monkeypatch):
    backend = NodaliaBackend(catalog, Opener())
    run(backend, "nodalia:brujula", "install")
    monkeypatch.setattr(nodalia_module, "_native_brujula_present", lambda: True)
    assert "nodalia:brujula" in [p.id for p in backend.list_installed()]
    assert "nodalia:brujula" not in [p.id for p in backend.list_updates()]
    with pytest.raises(NxpmError):
        run(backend, "nodalia:brujula", "update")
    run(backend, "nodalia:brujula", "remove")
    assert backend.list_installed() == []


class NoRelease:
    """A GitHub where none of the repositories has published anything."""

    def __init__(self):
        self.calls = []

    def open(self, request, timeout=30):
        self.calls.append(request.full_url)
        raise urllib.error.HTTPError(request.full_url, 404, "Not Found", None, None)


class Unreachable:
    def open(self, *_args, **_kwargs):
        raise OSError("no network")


def listed(backend):
    backend.check_catalog()
    return {package.id: package for package in backend.list_catalog()}


def test_an_app_without_a_published_release_says_so(home, catalog):
    packages = listed(NodaliaBackend(catalog, NoRelease()))
    assert packages and all(package.unpublished for package in packages.values())


def test_a_release_without_the_appimage_counts_as_unpublished(home, catalog):
    class SourceOnly(Opener):
        def open(self, request, timeout=30):
            return Body(json.dumps({"tag_name": "v1.0.0", "assets": []}).encode())

    assert listed(NodaliaBackend(catalog, SourceOnly()))["nodalia:brujula"].unpublished


def test_offline_nobody_is_called_unpublished(home, catalog):
    packages = listed(NodaliaBackend(catalog, Unreachable()))
    assert packages and not any(package.unpublished for package in packages.values())


def test_a_published_or_installed_app_is_not_unpublished(home, catalog):
    backend = NodaliaBackend(catalog, Opener())
    assert not listed(backend)["nodalia:brujula"].unpublished
    run(backend, "nodalia:brujula", "install")
    assert not listed(NodaliaBackend(catalog, NoRelease()))["nodalia:brujula"].unpublished


def test_the_engine_checks_the_catalogue(home, catalog):
    engine = Engine(load_config(Path("/does/not/exist")), {"nodalia": NodaliaBackend(catalog, NoRelease())})
    assert all(package.unpublished for package in engine.check_catalog("nodalia"))


def test_a_failed_check_is_not_repeated_at_once(home, catalog):
    class Counting(Unreachable):
        calls = 0

        def open(self, *args, **kwargs):
            Counting.calls += 1
            return super().open(*args, **kwargs)

    now = {"t": 0.0}
    backend = NodaliaBackend(catalog, Counting(), clock=lambda: now["t"])
    backend.check_catalog()
    first = Counting.calls
    backend.check_catalog()
    assert Counting.calls == first
    now["t"] = nodalia_module.RETRY_SECONDS + 1
    backend.check_catalog()
    assert Counting.calls == 2 * first


def test_checks_that_overlap_ask_for_each_release_once(home, catalog):
    class Slow(NoRelease):
        def open(self, request, timeout=30):
            time.sleep(0.05)
            return super().open(request, timeout)

    alone = NoRelease()
    NodaliaBackend(catalog, alone).check_catalog()
    slow = Slow()
    backend = NodaliaBackend(catalog, slow)
    with ThreadPoolExecutor(max_workers=2) as pool:
        for done in [pool.submit(backend.check_catalog) for _ in range(2)]:
            done.result()
    assert len(slow.calls) == len(alone.calls)


def test_a_slow_check_answers_in_time_and_finishes_later(home, catalog, monkeypatch):
    # The Store gives the daemon a deadline: the check must not outlast it.
    monkeypatch.setattr(nodalia_module, "CHECK_SECONDS", 0.05, raising=False)
    release = threading.Event()

    class Held(NoRelease):
        def open(self, request, timeout=30):
            release.wait(5)
            return super().open(request, timeout)

    backend = NodaliaBackend(catalog, Held())
    started = time.monotonic()
    backend.check_catalog()
    assert time.monotonic() - started < 2
    assert not any(package.unpublished for package in backend.list_catalog())
    # What was still being asked is kept for the next listing.
    release.set()
    deadline = time.monotonic() + 5
    while not all(package.unpublished for package in backend.list_catalog()):
        assert time.monotonic() < deadline
        time.sleep(0.01)
