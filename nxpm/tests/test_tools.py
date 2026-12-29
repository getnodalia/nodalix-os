import contextlib
import json
import subprocess
from pathlib import Path

import pytest

from nxpm import engine as engine_module
from nxpm import pacman_cli
from nxpm.backends import tools
from nxpm.backends.tools import ToolsBackend, load_entries, privileged_change
from nxpm.config import load_config
from nxpm.errors import NxpmError

SHIPPED = Path(__file__).resolve().parents[1] / "share" / "tools.json"
REPOSITORIES = """extra git 2.50.0-1 [installed: 2.49.0-1]
extra docker 29.0.0-1
extra docker-compose 5.0.0-1
core base-devel 1-2
"""


class Pacman:
    """Answers queries and records what would change the system."""

    def __init__(self, installed="git 2.49.0-1\nbase 3-2\n", code=0, enabled=False):
        self.installed = installed
        self.code = code
        self.enabled = enabled
        self.changes = []

    def __call__(self, argv, **kwargs):
        out, code = "", 0
        if argv[1:] == ["-Q"]:
            out = self.installed
        elif argv[1:] == ["-Sl"]:
            out = REPOSITORIES
        elif argv[1] == "is-enabled":
            code = 0 if self.enabled else 1
        else:
            self.changes.append(argv)
            code = self.code if argv[0] == tools.PACMAN else 0
        return subprocess.CompletedProcess(argv, code, out, "")


@pytest.fixture
def catalog(tmp_path):
    path = tmp_path / "tools.json"
    rows = [
        {"id": "git", "name": "Git", "packages": ["git"]},
        {"id": "docker", "name": "Docker", "packages": ["docker", "docker-compose"], "enable": "docker.socket"},
        {"id": "elsewhere", "name": "Elsewhere", "packages": ["not-in-any-repository"]},
    ]
    path.write_text(json.dumps({"tools": rows}))
    return path


@pytest.fixture
def root(monkeypatch):
    monkeypatch.setattr(tools.os, "geteuid", lambda: 0)


@pytest.fixture
def upgrade(monkeypatch):
    """What an install asks of pacman through ``apply_packages``; ``fails`` makes it fail."""

    class Upgrade:
        ran = []
        fails = False

    def run(argv, _parser, _progress, _cancelled):
        Upgrade.ran.append(argv)
        if Upgrade.fails:
            raise NxpmError("failed", "pacman failed.")

    monkeypatch.setattr(pacman_cli, "_run", run)
    monkeypatch.setattr(pacman_cli, "_prepare_staging", lambda _staging, _database: None)
    monkeypatch.setattr(pacman_cli, "database_path", lambda: Path("/nowhere"))
    monkeypatch.setattr(pacman_cli, "_stay_awake", contextlib.nullcontext)
    return Upgrade


def test_the_catalogue_says_what_is_installed_and_offers_only_what_exists(catalog):
    listed = {p.id: p for p in ToolsBackend(catalog=catalog, run=Pacman()).list_catalog()}
    assert set(listed) == {"tool:git", "tool:docker"}
    assert listed["tool:git"].installed and listed["tool:git"].version == "2.49.0-1"
    assert listed["tool:git"].available_version == "2.50.0-1"
    assert not listed["tool:docker"].installed and listed["tool:docker"].version == ""


def test_a_tool_is_installed_only_when_all_its_packages_are(catalog):
    half = Pacman(installed="docker 29.0.0-1\n")
    listed = {p.id: p for p in ToolsBackend(catalog=catalog, run=half).list_catalog()}
    assert not listed["tool:docker"].installed


def test_listing_fails_loudly_when_pacman_does(catalog):
    def broken(argv, **kwargs):
        return subprocess.CompletedProcess(argv, 1, "", "error: could not open database")

    with pytest.raises(NxpmError, match="could not open database"):
        ToolsBackend(catalog=catalog, run=broken).list_catalog()


def test_install_upgrades_the_system_in_the_same_transaction(catalog, root, upgrade):
    pacman = Pacman()
    assert privileged_change("install", "tool:docker", catalog, pacman) == 0
    download, install = upgrade.ran
    for argv, operation in ((download, "-Syuw"), (install, "-Syu")):
        assert argv[:2] == ["pacman", operation]
        assert "--ignore=linux-nodalix" in argv
        assert argv[-4:] == ["--needed", "--", "docker", "docker-compose"]
    assert pacman.changes == [[tools.SYSTEMCTL, "enable", "--now", "docker.socket"]]


def test_a_failed_install_enables_nothing(catalog, root, upgrade):
    upgrade.fails = True
    pacman = Pacman()
    with pytest.raises(NxpmError):
        privileged_change("install", "tool:docker", catalog, pacman)
    assert pacman.changes == []


@pytest.mark.parametrize("package_id", ["tool:unknown", "pacman:git"])
def test_root_changes_only_what_the_catalogue_names(catalog, root, upgrade, package_id):
    pacman = Pacman()
    with pytest.raises(NxpmError):
        privileged_change("install", package_id, catalog, pacman)
    assert pacman.changes == [] and upgrade.ran == []


def test_changes_need_root(catalog, monkeypatch):
    monkeypatch.setattr(tools.os, "geteuid", lambda: 1000)
    pacman = Pacman()
    with pytest.raises(NxpmError) as refused:
        privileged_change("install", "tool:git", catalog, pacman)
    assert refused.value.code == "authorization-required" and pacman.changes == []


def test_remove_takes_the_installed_packages_and_stops_the_service(catalog, root):
    pacman = Pacman(installed="docker 29.0.0-1\n", enabled=True)
    assert privileged_change("remove", "tool:docker", catalog, pacman) == 0
    assert pacman.changes == [
        [tools.SYSTEMCTL, "disable", "--now", "docker.socket"],
        [tools.PACMAN, "-Rs", "--noconfirm", "--", "docker"],
    ]


def test_a_refused_removal_leaves_the_service_as_it_was(catalog, root):
    pacman = Pacman(installed="docker 29.0.0-1\n", enabled=True, code=1)
    assert privileged_change("remove", "tool:docker", catalog, pacman) == 1
    assert pacman.changes[-1] == [tools.SYSTEMCTL, "enable", "--now", "docker.socket"]


def test_names_that_could_be_options_or_paths_are_refused(tmp_path):
    rows = [
        {"id": "good", "packages": ["git"]},
        {"id": "option", "packages": ["--overwrite=*"]},
        {"id": "path", "packages": ["/tmp/x.pkg.tar.zst"]},
        {"id": "empty", "packages": []},
        {"id": "unit", "packages": ["git"], "enable": "../../x.service"},
    ]
    path = tmp_path / "t.json"
    path.write_text(json.dumps({"tools": rows}))
    assert list(load_entries(path)) == ["good"]


def test_every_shipped_tool_is_read():
    rows = json.loads(SHIPPED.read_text())["tools"]
    entries = load_entries(SHIPPED)
    assert len(entries) == len(rows)
    assert {entry["group"] for entry in entries.values()} == set(tools.GROUPS)


def _engine(tmp_path, pacman_enabled=True):
    config = load_config(tmp_path / "absent.json")
    config.sources["pacman"].enabled = pacman_enabled
    backends = {"tool": ToolsBackend(), "pacman": object()}
    return engine_module.Engine(config, backends)


def _finished(engine, transaction):
    import time

    for _ in range(500):
        current = engine.transactions.get(transaction.id)
        if current.state not in {"queued", "running"}:
            return current
        time.sleep(0.01)
    raise AssertionError("the transaction did not finish")


@pytest.mark.parametrize("error", ["", "error: target not found"])
def test_the_service_installs_through_its_polkit_helper(tmp_path, monkeypatch, error):
    ran = []

    def run_helper(argv, progress):
        ran.append(argv)
        if error:
            raise NxpmError("failed", error)

    monkeypatch.setattr(engine_module, "ensure_package_manager_idle", lambda: None)
    monkeypatch.setattr(engine_module.os, "geteuid", lambda: 1000)
    monkeypatch.setattr(engine_module.os.path, "isfile", lambda _path: True)
    monkeypatch.setattr(engine_module.privileged, "run_helper", run_helper)
    monkeypatch.delenv("NXPM_NO_PKEXEC", raising=False)

    engine = _engine(tmp_path)
    done = _finished(engine, engine.install("tool:git", "tool"))
    assert ran == [["pkexec", "/usr/lib/nodalix-nxpm/install-tool", "tool:git"]]
    assert done.state == ("failed" if error else "succeeded")
    assert done.error == error


def test_tools_are_not_updated_one_by_one(tmp_path):
    with pytest.raises(NxpmError, match="rest of the system"):
        _engine(tmp_path).update("tool:git")


def test_turning_pacman_off_turns_tool_changes_off(tmp_path):
    with pytest.raises(NxpmError) as refused:
        _engine(tmp_path, pacman_enabled=False).install("tool:git", "tool")
    assert refused.value.code == "disabled"
