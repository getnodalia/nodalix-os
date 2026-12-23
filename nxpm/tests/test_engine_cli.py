"""Searching, resolving names, updating everything and the command line."""

from __future__ import annotations

import json
import subprocess
from pathlib import Path

import pytest

from nxpm import cli
from nxpm.config import load_config
from nxpm.engine import Engine
from nxpm.errors import NxpmError
from nxpm.model import Package


def flatpak(name, app_id, **extra):
    return Package(
        id=f"flatpak:user:app/{app_id}/x86_64/stable", name=name, source="flatpak", kind="app",
        appstream_id=app_id, **extra,
    )


def pacman(name, **extra):
    return Package(id=f"pacman:{name}", name=name, source="pacman", **extra)


class Backend:
    def __init__(self, found=(), updates=(), fail=False, broken=()):
        self.found = list(found)
        self.updates = list(updates)
        self.fail = fail
        self.broken = set(broken)
        self.applied = []
        self.system = []

    def search(self, query):
        if self.fail:
            raise RuntimeError("no network")
        return [item for item in self.found if query.casefold() in f"{item.name} {item.id} {item.summary}".casefold()]

    def list_installed(self):
        return [item for item in self.found if item.installed]

    def list_updates(self):
        if self.fail:
            raise RuntimeError("no network")
        return self.updates

    def details(self, package_id):
        return next(item for item in self.found if item.id == package_id)

    def apply(self, package_id, operation, progress):
        if package_id in self.broken:
            raise NxpmError("failed", "broken download")
        self.applied.append((operation, package_id))
        progress(1.0, "done")

    def upgrade_system(self, progress):
        self.system.append("upgrade")


def engine(**backends):
    return Engine(load_config(Path("/does/not/exist")), backends)


def test_the_exact_name_comes_first():
    found = engine(
        pacman=Backend([pacman("gitui", summary="a git tool"), pacman("tig", summary="git viewer"), pacman("git")]),
    ).search("git")
    assert [item.name for item in found] == ["git", "gitui", "tig"]


def test_a_name_means_the_best_source():
    subject = engine(
        flatpak=Backend([flatpak("Firefox", "org.mozilla.firefox")]),
        pacman=Backend([pacman("firefox"), pacman("firefox-i18n-es")]),
    )
    assert [item.source for item in subject.resolve("Firefox")] == ["flatpak", "pacman"]
    assert subject.resolve("firefox", source="pacman")[0].id == "pacman:firefox"
    assert subject.resolve("fire") == []


def test_one_broken_source_does_not_hide_the_others():
    problems = []
    subject = engine(flatpak=Backend(fail=True), pacman=Backend([pacman("git")]))
    assert [item.name for item in subject.search("git", errors=problems)] == ["git"]
    assert problems == ["flatpak: no network"]
    with pytest.raises(RuntimeError):
        engine(flatpak=Backend(fail=True)).search("git")


def helpers(monkeypatch, tmp_path, status=0):
    """Pretend the system package is installed and record what pkexec would run."""

    for name in ("upgrade-system", "install-package"):
        (tmp_path / name).write_text("")
    monkeypatch.delenv("NXPM_NO_PKEXEC", raising=False)
    monkeypatch.setattr("nxpm.engine.HELPER_DIR", str(tmp_path))
    monkeypatch.setattr("os.geteuid", lambda: 1000)
    calls = []

    def run_helper(argv, progress):
        calls.append(argv)
        if status:
            raise NxpmError("authorization-required", "Authorization was not granted.")

    monkeypatch.setattr("nxpm.privileged.run_helper", run_helper)
    return calls


def test_installing_an_official_package_goes_through_its_helper(monkeypatch, tmp_path):
    calls = helpers(monkeypatch, tmp_path)
    done = engine(pacman=Backend()).install("pacman:zsh", "pacman")
    assert done.state == "succeeded"
    assert calls == [["pkexec", str(tmp_path / "install-package"), "zsh"]]


def test_upgrade_all_does_the_system_then_every_application(monkeypatch, tmp_path):
    calls = helpers(monkeypatch, tmp_path)
    apps = Backend(updates=[
        flatpak("One", "org.example.One", installed=True, update=True),
        flatpak("Two", "org.example.Two", installed=True, update=True),
    ])
    apps.broken = {apps.updates[0].id}
    done = engine(flatpak=apps, pacman=Backend(updates=[pacman("bash", update=True)])).upgrade_all()
    assert calls == [["pkexec", str(tmp_path / "upgrade-system")]]
    assert [package for _operation, package in apps.applied] == [apps.updates[1].id]
    assert done.state == "failed" and "One: broken download" in done.error


def test_declining_the_password_stops_the_whole_upgrade(monkeypatch, tmp_path):
    helpers(monkeypatch, tmp_path, status=126)
    apps = Backend(updates=[flatpak("One", "org.example.One", installed=True, update=True)])
    done = engine(flatpak=apps, pacman=Backend(updates=[pacman("bash", update=True)])).upgrade_all()
    assert done.error_code == "authorization-required"
    assert apps.applied == []


def test_nothing_to_update_asks_for_no_password(monkeypatch, tmp_path):
    calls = helpers(monkeypatch, tmp_path)
    done = engine(flatpak=Backend(), pacman=Backend()).upgrade_all()
    assert done.state == "succeeded" and done.message == "Everything is up to date"
    assert calls == []


@pytest.fixture
def command_line(monkeypatch):
    def install(**backends):
        subject = engine(**backends)
        monkeypatch.setattr("nxpm.engine.build_engine", lambda: subject)
        return subject

    return install


def test_a_failed_operation_exits_with_an_error(command_line, capsys):
    package = flatpak("One", "org.example.One")
    command_line(flatpak=Backend([package], broken=[package.id]))
    assert cli.main(["install", "one", "-y"]) == 1
    assert "broken download" in capsys.readouterr().err


def test_installing_by_name_needs_a_yes_outside_a_terminal(command_line, monkeypatch, capsys):
    apps = Backend([flatpak("One", "org.example.One")])
    command_line(flatpak=apps)
    monkeypatch.setattr("sys.stdin.isatty", lambda: False)
    assert cli.main(["install", "one"]) == 2
    assert apps.applied == []
    assert cli.main(["--json", "install", "one", "-y"]) == 0
    assert json.loads(capsys.readouterr().out)["state"] == "succeeded"
    assert apps.applied == [("install", apps.found[0].id)]


def test_an_unknown_name_suggests_close_ones(command_line, capsys):
    command_line(flatpak=Backend([flatpak("Inkscape", "org.inkscape.Inkscape")]))
    assert cli.main(["install", "inks", "-y"]) == 2
    assert "Did you mean: Inkscape?" in capsys.readouterr().err


def test_search_prints_a_table(command_line, capsys):
    command_line(pacman=Backend([pacman("git", version="2.50-1", summary="version control")]))
    assert cli.main(["search", "git"]) == 0
    header, row = capsys.readouterr().out.splitlines()
    assert header.split() == ["NAME", "VERSION", "SOURCE", "DESCRIPTION"]
    assert row.split()[:3] == ["git", "2.50-1", "pacman"]


def test_an_appimage_that_matches_the_published_file_is_not_an_update(monkeypatch, tmp_path):
    import hashlib

    from nxpm.applications import applications_dir, update_catalog
    from nxpm.backends.appimage import AppImageBackend

    monkeypatch.setenv("NXPM_APPLICATIONS_DIR", str(tmp_path / "Applications"))
    monkeypatch.setenv("XDG_STATE_HOME", str(tmp_path / "state"))
    (applications_dir() / "Demo.AppImage").write_bytes(b"installed")
    record = {"name": "Demo", "file": "Demo.AppImage", "update_info": "gh-releases-zsync|o|r|latest|Demo-*.zsync"}
    update_catalog(lambda data: data["apps"].__setitem__("Demo", record))
    same = hashlib.sha256(b"installed").hexdigest()
    assert AppImageBackend(published=lambda _info: same).list_updates() == []
    # Having a channel is not having an update.
    assert [item.update for item in AppImageBackend().list_installed()] == [False]
    for published in ("0" * 64, ""):
        assert [item.id for item in AppImageBackend(published=lambda _info: published).list_updates()] == ["appimage:Demo"]
