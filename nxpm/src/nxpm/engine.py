"""Operations shared by the CLI and the D-Bus service."""

from __future__ import annotations

import logging
import os
import subprocess
import sys
import threading
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor

from nxpm import pacman_cli, privileged, rollback
from nxpm.backends.tools import privileged_change
from nxpm.config import Config, load_config
from nxpm.errors import NxpmError
from nxpm.grouping import choose_preferred, group_packages, names_of, preferred_only, relevance
from nxpm.model import Package, parse_package_id, validate_query
from nxpm.paths import state_dir
from nxpm.transactions import Transaction, TransactionManager

log = logging.getLogger("nxpm")

# Root-owned programs that Polkit authorizes by path. pkexec never runs the
# user's interpreter or a module found through the user's environment.
HELPER_DIR = "/usr/lib/nodalix-nxpm"
PACMAN_LOCK = "/var/lib/pacman/db.lck"
UPDATER_LOCK = "/var/lib/nodalix-updater/update.lock"


def _updater_flock_held(path: str) -> bool:
    """True only while another process holds the updater exclusive flock."""
    import fcntl

    if not os.path.exists(path):
        return False
    try:
        fd = os.open(path, os.O_RDWR)
    except OSError:
        return False
    try:
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        fcntl.flock(fd, fcntl.LOCK_UN)
        return False
    except BlockingIOError:
        return True
    finally:
        os.close(fd)


def ensure_package_manager_idle() -> None:
    """Refuse privileged pacman work while another Nodalix/ALPM client holds a lock."""
    updater_lock = os.environ.get("NXPM_UPDATER_LOCK", UPDATER_LOCK)
    if _updater_flock_held(updater_lock):
        raise NxpmError("busy", "Nodalix is already applying a system update.")
    pacman_lock = os.environ.get("NXPM_PACMAN_LOCK", PACMAN_LOCK)
    if os.path.exists(pacman_lock):
        raise NxpmError("busy", "Another package manager is using the system databases.")


class Progress:
    """What a backend reports through: a fraction, a sentence and whether it can stop."""

    def __init__(self, transaction: Transaction, manager: TransactionManager, start: float = 0.0, end: float = 1.0):
        self.transaction = transaction
        self.manager = manager
        self.start = start
        self.end = end

    @property
    def cancelled(self) -> threading.Event:
        return self.transaction.cancel_event

    def __call__(self, fraction: float, message: str) -> None:
        if fraction >= 0:
            self.transaction.progress = self.start + (self.end - self.start) * min(fraction, 1.0)
        if message:
            self.transaction.message = message
        self.manager.publish(self.transaction)

    def cancellable(self, flag: bool) -> None:
        if self.transaction.interruptible != flag:
            self.transaction.interruptible = flag
            self.manager.publish(self.transaction)

    def check_cancelled(self) -> None:
        if self.cancelled.is_set():
            raise NxpmError("cancelled", "Cancelled.")

    def part(self, start: float, end: float) -> "Progress":
        span = self.end - self.start
        return Progress(self.transaction, self.manager, self.start + span * start, self.start + span * end)


class Engine:
    def __init__(self, config: Config, backends: dict, transactions: TransactionManager | None = None) -> None:
        self.config = config
        self.backends = backends
        self.transactions = transactions or TransactionManager()
        # Different sources are asked at the same time; one source never twice at once.
        self._locks: defaultdict[str, threading.RLock] = defaultdict(threading.RLock)

    def sources(self) -> list[dict]:
        rows = []
        for name, spec in self.config.sources.items():
            rows.append(
                {
                    "id": name,
                    "enabled": spec.enabled and spec.implemented,
                    "implemented": spec.implemented,
                    "reason": spec.reason,
                }
            )
        return rows

    def search(self, query: str, errors: list[str] | None = None) -> list[Package]:
        text = validate_query(query)
        found = self._gather(self.config.active_sources(), "search", text, errors=errors)
        chosen = preferred_only(group_packages(found, self.config.preference))
        chosen.sort(key=lambda item: (-relevance(text, item), self._rank(item.source), item.name.casefold()))
        return chosen

    def list_installed(self, source: str = "", errors: list[str] | None = None) -> list[Package]:
        names = self._selected(source)
        if source:
            return self._ask(source, "list_installed")
        return self._gather(names, "list_installed", errors=errors)

    def list_catalog(self, source: str) -> list[Package]:
        """Everything a curated source offers, installed or not."""

        names = self._selected(source)
        backend = self.backends[names[0]]
        if not hasattr(backend, "list_catalog"):
            raise NxpmError("unsupported", "That source has no catalogue to list.")
        return self._ask(names[0], "list_catalog")

    def check_catalog(self, source: str) -> list[Package]:
        """The catalogue, after asking its makers what they have published."""

        backend = self.backends[self._selected(source)[0]]
        if hasattr(backend, "check_catalog"):
            # Outside the source's lock: a slow network must not hold up the plain listing.
            backend.check_catalog()
        return self.list_catalog(source)

    def list_updates(self, errors: list[str] | None = None) -> list[Package]:
        packages = self._gather(self.config.active_sources(), "list_updates", errors=errors)
        return group_packages(packages, self.config.preference)

    def details(self, package_id: str) -> Package:
        source, _payload = parse_package_id(package_id)
        self._backend(source)
        return self._ask(source, "details", package_id)

    def resolve(self, name: str, source: str = "", installed: bool = False) -> list[Package]:
        """The packages a person means by a short name, the best one first."""

        wanted = validate_query(name).casefold()
        if installed:
            found = self.list_installed(source)
        elif source:
            self._selected(source)
            found = self._ask(source, "search", wanted)
        else:
            found = self._gather(self.config.active_sources(), "search", wanted)
        exact = [
            item for item in found
            if wanted in names_of(item) and (item.kind != "runtime" or item.appstream_id.casefold() == wanted)
        ]
        if not exact:
            return []
        exact.sort(key=lambda item: (not item.installed, self._rank(item.source)))
        best = choose_preferred(exact, self.config.preference)
        return [best, *[item for item in exact if item is not best]]

    def preview(self, operation: str, package_id: str = "") -> list[Package]:
        """What an install or a full upgrade would download. Changes nothing."""

        if operation == "upgrade":
            updates = self.list_updates()
            if any(item.source == "pacman" for item in updates):
                fresh = getattr(self.backends["pacman"], "updates_are_fresh", None)
                sizes = {name: size for name, _version, size in pacman_cli.preview([], synced=fresh)}
                for item in updates:
                    if item.source == "pacman":
                        item.size = sizes.get(item.id.split(":", 1)[1], 0)
            return updates
        if operation != "install":
            raise NxpmError("invalid-input", "NXPM can preview an install or an upgrade.")
        source, payload = parse_package_id(package_id)
        self._backend(source)
        if source != "pacman":
            return [self._ask(source, "details", package_id)]
        return [
            Package(id=f"pacman:{name}", name=name, source="pacman", version=version, size=size)
            for name, version, size in pacman_cli.preview([payload])
        ]

    def install(self, package_id: str, source: str) -> Transaction:
        return self._change("install", package_id, source)

    def remove(self, package_id: str, source: str) -> Transaction:
        return self._change("remove", package_id, source)

    def update(self, package_id: str) -> Transaction:
        source, _payload = parse_package_id(package_id)
        if source == "pacman":
            raise NxpmError(
                "unsupported",
                "Official repository updates are applied together. Use a full system update.",
            )
        return self._change("update", package_id, source)

    def upgrade_system(self) -> Transaction:
        self._require_system_changes("Official repository updates are disabled.")

        def runner(transaction: Transaction, manager: TransactionManager) -> None:
            self._upgrade_pacman(transaction, manager, Progress(transaction, manager))

        return self.transactions.submit("upgrade-system", "pacman:*", "pacman", runner)

    def upgrade_all(self) -> Transaction:
        """Everything with a newer version: the system first, then each application."""

        def runner(transaction: Transaction, manager: TransactionManager) -> None:
            self._upgrade_everything(transaction, manager, Progress(transaction, manager))

        return self.transactions.submit("upgrade-all", "*", "nxpm", runner)

    def changes(self, limit: int = 20) -> list[rollback.Change]:
        """The latest official package transactions, whoever made them."""

        self._require_system_changes("Official repository changes are disabled.")
        return rollback.read_changes(limit=limit)

    def plan_undo(self, change_id: str = "") -> rollback.Plan:
        """What undoing a change would do, or why it cannot be. Changes nothing."""

        self._require_system_changes()
        change = rollback.find_change(change_id)
        plan = rollback.plan_undo(change, rollback.installed_versions(), rollback.cache_directories())
        rollback.check_dependents(plan)
        return plan

    def undo(self, change_id: str = "") -> Transaction:
        """Put back the versions from before a pacman transaction (the latest by default)."""

        self._require_system_changes()
        # Fixed now, so that what runs is what was asked about.
        identifier = rollback.find_change(change_id).id

        def runner(transaction: Transaction, manager: TransactionManager) -> None:
            ensure_package_manager_idle()
            # Refused here, before asking for a password, when it cannot be done.
            self.plan_undo(identifier)
            progress = Progress(transaction, manager)
            if os.geteuid() == 0:
                self.backends["pacman"].undo(identifier, progress)
                return
            self._run_streaming(transaction, manager, progress, ("undo-change", "privileged-undo"), identifier)
            progress(1.0, "The change was undone")

        return self.transactions.submit("undo", "pacman:*", "pacman", runner)

    def _upgrade_pacman(self, transaction: Transaction, manager: TransactionManager, progress: Progress) -> None:
        ensure_package_manager_idle()
        if os.geteuid() == 0:
            self.backends["pacman"].upgrade_system(progress)
            return
        self._run_streaming(transaction, manager, progress, ("upgrade-system", "privileged-upgrade"))
        progress(1.0, "System update finished")

    def _upgrade_everything(self, transaction: Transaction, manager: TransactionManager, progress: Progress) -> None:
        progress(0.01, "Looking for updates")
        progress.cancellable(True)
        unreachable: list[str] = []
        updates = self.list_updates(errors=unreachable)
        progress.check_cancelled()
        pacman = self.backends.get("pacman") if "pacman" in self.config.active_sources() else None
        # Without a fresh check the list may be stale: upgrade the system anyway.
        system = pacman is not None and (
            any(item.source == "pacman" for item in updates) or not getattr(pacman, "updates_are_fresh", True)
        )
        # System-wide Flatpak applications have their own root timer in Nodalix.
        apps = [
            item for item in updates
            if item.source != "pacman" and not item.id.startswith("flatpak:system:")
        ]
        if not system and not apps:
            if unreachable:
                raise NxpmError("failed", "Could not look for updates. " + " ".join(unreachable))
            progress(1.0, "Everything is up to date")
            return
        failures = list(unreachable)
        split = 0.05 if not system else 1.0 if not apps else 0.6
        if system:
            try:
                self._upgrade_pacman(transaction, manager, progress.part(0.02, split))
            except NxpmError as exc:
                # Declining the password or cancelling stops everything.
                if exc.code in {"cancelled", "authorization-required"}:
                    raise
                failures.append(f"System: {exc.message}")
        step = (1.0 - split) / max(len(apps), 1)
        for index, item in enumerate(apps):
            progress.cancellable(True)
            progress.check_cancelled()
            part = progress.part(split + step * index, split + step * (index + 1))
            part(0.0, f"Updating {item.name}")
            progress.cancellable(False)
            try:
                self._backend(item.source).apply(item.id, "update", part)
            except Exception as exc:
                # An update channel NXPM only reports (zsync) is not a failure.
                if isinstance(exc, NxpmError) and exc.code == "unsupported":
                    continue
                if progress.cancelled.is_set():
                    raise NxpmError("cancelled", "Cancelled.") from exc
                failures.append(f"{item.name}: {exc}")
        if failures:
            raise NxpmError("failed", "Some updates could not be applied. " + " ".join(failures))
        progress(1.0, "Everything is up to date")

    def _require_system_changes(self, message: str = "Official repository changes are disabled.") -> None:
        if "pacman" not in self.backends or not self.config.sources["pacman"].enabled:
            raise NxpmError("disabled", message)

    def _install_system_package(self, package_id: str) -> Transaction:
        """Install one official package together with a full upgrade (``-Syu``)."""

        self._require_system_changes()
        _source, name = parse_package_id(package_id)

        def runner(transaction: Transaction, manager: TransactionManager) -> None:
            ensure_package_manager_idle()
            progress = Progress(transaction, manager)
            if os.geteuid() == 0:
                self.backends["pacman"].install_packages([name], progress)
                return
            self._run_streaming(transaction, manager, progress, ("install-package", "privileged-install"), name)
            progress(1.0, "Installed")

        return self.transactions.submit("install", package_id, "pacman", runner)

    def _remove_system_package(self, package_id: str) -> Transaction:
        self._require_system_changes()

        def runner(transaction: Transaction, manager: TransactionManager) -> None:
            ensure_package_manager_idle()
            if os.geteuid() == 0:
                self.backends["pacman"].remove_package(package_id, Progress(transaction, manager))
                return
            self._run_privileged(transaction, manager, ("remove-package", "privileged-remove"), "Package removed", package_id)

        return self.transactions.submit("remove", package_id, "pacman", runner)

    def _helper_argv(self, command: tuple[str, str], arguments: tuple[str, ...]) -> list[str]:
        helper_name, cli_name = command
        helper = os.path.join(HELPER_DIR, helper_name)
        if os.environ.get("NXPM_NO_PKEXEC") == "1":
            # Development and tests: the caller is already authorized.
            return [sys.executable, "-m", "nxpm", cli_name, *arguments]
        if os.path.isfile(helper):
            return ["pkexec", helper, *arguments]
        raise NxpmError(
            "unsupported",
            "NXPM is not installed system-wide, so it cannot ask for administrator authorization.",
        )

    def _run_streaming(
        self, transaction: Transaction, manager: TransactionManager, progress: Progress,
        command: tuple[str, str], *arguments: str,
    ) -> None:
        argv = self._helper_argv(command, arguments)
        transaction.message = "Waiting for administrator authorization"
        manager.publish(transaction)
        privileged.run_helper(argv, progress)

    def _run_privileged(
        self, transaction: Transaction, manager: TransactionManager, command: tuple[str, str], done: str, *arguments: str
    ) -> None:
        argv = self._helper_argv(command, arguments)
        transaction.message = "Waiting for administrator authorization"
        manager.publish(transaction)
        completed = subprocess.run(argv, capture_output=True, text=True, check=False)
        if completed.returncode != 0:
            detail = (completed.stderr or completed.stdout or "Authorization was not granted.").strip()
            # pkexec answers 126 when the dialog is dismissed and 127 when not authorized.
            code = "authorization-required" if completed.returncode in (126, 127) else "failed"
            # The helper is this same program: its own errors read "code: sentence".
            prefix, _, rest = detail.partition(": ")
            if prefix in {"busy", "not-found", "invalid-input"}:
                code, detail = prefix, rest
            raise NxpmError(code, detail)
        transaction.message = done
        transaction.progress = 1.0

    def import_file(self, kind: str, path: str) -> Transaction:
        if kind not in {"appimage", "deb"}:
            raise NxpmError("invalid-input", "NXPM can import an AppImage or a Debian package.")
        backend = self._backend("appimage")

        def runner(transaction: Transaction, manager: TransactionManager) -> None:
            package = backend.import_file(kind, path, Progress(transaction, manager))
            transaction.message = package.summary or package.id

        return self.transactions.submit("import", "appimage:import", "appimage", runner)

    def permissions(self, package_id: str) -> list[dict]:
        source, _payload = parse_package_id(package_id)
        if source != "flatpak":
            raise NxpmError("unsupported", "Permission control is available for Flatpak applications.")
        return self._backend("flatpak").permissions(package_id)

    def reset_permissions(self, package_id: str) -> list[dict]:
        source, _payload = parse_package_id(package_id)
        if source != "flatpak":
            raise NxpmError("unsupported", "Permission control is available for Flatpak applications.")
        return self._backend("flatpak").reset_permissions(package_id)

    def _change(self, operation: str, package_id: str, source: str) -> Transaction:
        parsed_source, _payload = parse_package_id(package_id)
        if source and source != parsed_source:
            raise NxpmError("invalid-input", "The requested source does not match the package.")
        if parsed_source == "pacman":
            if operation == "remove":
                return self._remove_system_package(package_id)
            if operation == "install":
                return self._install_system_package(package_id)
            raise NxpmError(
                "unsupported",
                "Updating one official package would leave the system partly updated. Use a full system update.",
            )
        if parsed_source == "tool":
            return self._change_tool(operation, package_id)
        if parsed_source not in {"flatpak", "appimage", "nodalia", "vendor", "release"}:
            raise NxpmError("unsupported", "That software source cannot be changed.")
        backend = self._backend(parsed_source)

        def runner(transaction: Transaction, manager: TransactionManager) -> None:
            backend.apply(package_id, operation, Progress(transaction, manager))

        return self.transactions.submit(operation, package_id, parsed_source, runner)

    def _change_tool(self, operation: str, package_id: str) -> Transaction:
        self._selected("tool")
        self._require_system_changes()
        if operation not in {"install", "remove"}:
            raise NxpmError("unsupported", "Tools are updated with the rest of the system.")
        done = "Installed" if operation == "install" else "Removed"

        def runner(transaction: Transaction, manager: TransactionManager) -> None:
            ensure_package_manager_idle()
            progress = Progress(transaction, manager)
            if os.geteuid() == 0:
                code = privileged_change(
                    operation,
                    package_id,
                    progress=progress,
                    cancelled=progress.cancelled,
                    cancellable=progress.cancellable,
                )
                if code != 0:
                    raise NxpmError("failed", "pacman could not complete the change.")
            else:
                command = (f"{operation}-tool", f"privileged-{operation}-tool")
                self._run_streaming(transaction, manager, progress, command, package_id)
            progress(1.0, done)

        return self.transactions.submit(operation, package_id, "tool", runner)

    def _ask(self, source: str, method: str, *arguments) -> list[Package]:
        with self._locks[source]:
            return getattr(self.backends[source], method)(*arguments)

    def _gather(self, names: list[str], method: str, *arguments, errors: list[str] | None = None) -> list[Package]:
        """Ask every source at once. One that fails does not take the others with it."""

        present = [name for name in names if name in self.backends]
        if not present:
            return []
        with ThreadPoolExecutor(max_workers=len(present)) as pool:
            futures = [(name, pool.submit(self._ask, name, method, *arguments)) for name in present]
        packages: list[Package] = []
        failures: list[Exception] = []
        for name, future in futures:
            try:
                packages.extend(future.result())
            except Exception as exc:
                log.warning("%s: %s failed: %s", name, method, exc)
                failures.append(exc)
                if errors is not None:
                    errors.append(f"{name}: {exc}")
        if len(failures) == len(present):
            raise failures[0]
        return packages

    def _rank(self, source: str) -> int:
        preference = self.config.preference
        return preference.index(source) if source in preference else len(preference)

    def _selected(self, source: str) -> list[str]:
        if not source:
            return self.config.active_sources()
        if source not in self.config.sources:
            raise NxpmError("invalid-input", "Unknown software source.")
        spec = self.config.sources[source]
        if not spec.implemented:
            raise NxpmError("disabled", spec.reason)
        if not spec.enabled:
            raise NxpmError("disabled", f"{source} is turned off.")
        if source not in self.backends:
            raise NxpmError("disabled", f"{source} is not available.")
        return [source]

    def _backend(self, source: str):
        self._selected(source)
        return self.backends[source]


def build_engine(config: Config | None = None) -> Engine:
    loaded = config or load_config()
    backends = {}
    if loaded.sources["tool"].enabled and loaded.sources["tool"].implemented:
        from nxpm.backends.tools import ToolsBackend

        backends["tool"] = ToolsBackend()
    if loaded.sources["flatpak"].enabled and loaded.sources["flatpak"].implemented:
        from nxpm.backends.flatpak import FlatpakBackend

        backends["flatpak"] = FlatpakBackend()
    if loaded.sources["pacman"].enabled and loaded.sources["pacman"].implemented:
        from nxpm.backends.pacman import PacmanBackend

        backends["pacman"] = PacmanBackend(update_checker=pacman_cli.check_updates)
    if loaded.sources["appimage"].enabled and loaded.sources["appimage"].implemented:
        from nxpm.backends.appimage import AppImageBackend
        from nxpm.updates_appimage import published_digest

        backends["appimage"] = AppImageBackend(published=published_digest)
    if loaded.sources["nodalia"].enabled and loaded.sources["nodalia"].implemented:
        from nxpm.backends.nodalia import NodaliaBackend

        backends["nodalia"] = NodaliaBackend()
    if loaded.sources["vendor"].enabled and loaded.sources["vendor"].implemented:
        from nxpm.backends.vendor import VendorBackend

        backends["vendor"] = VendorBackend()
    if loaded.sources["release"].enabled and loaded.sources["release"].implemented:
        from nxpm.backends.releases import ReleaseBackend

        backends["release"] = ReleaseBackend()
    for name, spec in loaded.sources.items():
        if spec.enabled and not spec.implemented:
            log.warning("%s was requested but stays disabled: %s", name, spec.reason)
    return Engine(loaded, backends, TransactionManager(history_file=state_dir() / "history.json"))
