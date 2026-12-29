"""Command line. It calls the same engine as the D-Bus service."""

from __future__ import annotations

import argparse
import json
import logging
import os
import shutil
import signal
import sys

from nxpm.errors import NxpmError

_PRIVILEGED = {
    "privileged-upgrade",
    "privileged-install",
    "privileged-remove",
    "privileged-undo",
    "privileged-install-tool",
    "privileged-remove-tool",
}


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="nxpm", description="Nodalix Package Manager")
    parser.add_argument("--json", action="store_true", help="Print machine-readable JSON")
    sub = parser.add_subparsers(dest="command", required=True)

    sub.add_parser("sources", help="Show software sources and whether they are implemented")
    sub.add_parser("daemon", help="Run the session service")
    sub.add_parser("check", help="Look for updates and record them, without installing")
    sub.add_parser("updates", help="List available updates")
    sub.add_parser("privileged-upgrade", help=argparse.SUPPRESS)
    sub.add_parser("privileged-install", help=argparse.SUPPRESS).add_argument("names", nargs="+")
    sub.add_parser("privileged-remove", help=argparse.SUPPRESS).add_argument("package_id")
    sub.add_parser("privileged-undo", help=argparse.SUPPRESS).add_argument("change_id")

    for name in ("privileged-install-tool", "privileged-remove-tool"):
        sub.add_parser(name, help=argparse.SUPPRESS).add_argument("package_id")

    installed = sub.add_parser("list", help="List installed packages")
    installed.add_argument("--source", default="", choices=["", "flatpak", "pacman", "appimage", "nodalia", "vendor", "release", "tool"])

    catalog = sub.add_parser("catalog", help="List everything a curated source offers")
    catalog.add_argument("source", choices=["nodalia", "vendor", "release", "tool"])

    imported = sub.add_parser("import", help="Copy an AppImage or Debian package into ~/Applications")
    imported.add_argument("kind", choices=["appimage", "deb"])
    imported.add_argument("path")

    permissions = sub.add_parser("permissions", help="Show the permissions a Flatpak declares")
    permissions.add_argument("package_id")

    reset = sub.add_parser("permissions-reset", help="Remove local Flatpak overrides for one user application")
    reset.add_argument("package_id")

    search = sub.add_parser("search", help="Search every source")
    search.add_argument("query")

    show = sub.add_parser("show", aliases=["info"], help="Show one package, by name or id")
    show.add_argument("package")
    show.add_argument("--source", default="", help="Only look in this source")

    install = sub.add_parser("install", help="Install by name or id, from the best source")
    install.add_argument("packages", nargs="+")
    install.add_argument("--source", default="", help="Only look in this source")
    install.add_argument("-y", "--yes", action="store_true", help="Do not ask")
    install.add_argument("--dry-run", action="store_true", help="Show what would be downloaded")

    remove = sub.add_parser("remove", help="Remove an installed package, by name or id")
    remove.add_argument("packages", nargs="+")
    remove.add_argument("--source", default="", help="Only look in this source")
    remove.add_argument("-y", "--yes", action="store_true", help="Do not ask")

    update = sub.add_parser("update", help="Update one application")
    update.add_argument("package")
    update.add_argument("--source", default="", help="Only look in this source")

    upgrade = sub.add_parser("upgrade", help="Update everything: system and applications")
    upgrade.add_argument("-y", "--yes", action="store_true", help="Do not ask")
    upgrade.add_argument("--dry-run", action="store_true", help="Show what would be updated")

    sub.add_parser("upgrade-system", help="Apply official repository updates together")

    changes = sub.add_parser("changes", help="Show the latest system package changes")
    changes.add_argument("--limit", type=int, default=10)

    undo = sub.add_parser("undo", help="Go back to the versions from before a system change")
    undo.add_argument("change_id", nargs="?", default="", help="Which change; the latest by default")
    undo.add_argument("-y", "--yes", action="store_true", help="Do not ask")
    undo.add_argument("--dry-run", action="store_true", help="Show what would be undone")

    status = sub.add_parser("status", help="Show a transaction")
    status.add_argument("transaction_id")

    cancel = sub.add_parser("cancel", help="Cancel a transaction that has not started")
    cancel.add_argument("transaction_id")

    history = sub.add_parser("history", help="Show finished operations")
    history.add_argument("--limit", type=int, default=20)

    sub.add_parser("install-session", help="Install the user service and the update check timer")

    args = parser.parse_args(argv)
    if args.command == "info":
        args.command = "show"
    # A source that fails is reported once, as a warning from the command itself.
    logging.basicConfig(level=logging.ERROR, format="nxpm: %(message)s")
    try:
        return run(args)
    except NxpmError as exc:
        print(f"{exc.code}: {exc.message}", file=sys.stderr)
        return 2
    except KeyboardInterrupt:
        print("", file=sys.stderr)
        return 130


def run(args) -> int:
    if args.command == "install-session":
        from nxpm.session import install_session

        install_session()
        return 0
    if args.command == "daemon":
        logging.getLogger().setLevel(logging.INFO)
        from nxpm.service import serve

        return serve()
    if args.command in _PRIVILEGED:
        return run_privileged(args)

    from nxpm.engine import build_engine

    engine = build_engine()
    command = args.command
    if command == "sources":
        return emit(args, engine.sources())
    if command == "list":
        return emit_packages(args, engine.list_installed(args.source))
    if command == "catalog":
        return emit_packages(args, engine.list_catalog(args.source))
    if command == "search":
        problems: list[str] = []
        found = engine.search(args.query, errors=problems)
        warn(problems)
        return emit_packages(args, found)
    if command == "show":
        return emit(args, engine.details(find(engine, args.package, args.source).id).to_dict())
    if command in {"updates", "check"}:
        updates, problems = look_for_updates(engine)
        if command == "check":
            from nxpm.check import record_check

            record_check([item.to_dict() for item in updates],
                         notify=engine.config.notify and engine.config.check_updates)
        return emit_packages(args, updates, empty="No updates found." if problems else "Everything is up to date.")
    if command == "install":
        return install_packages(args, engine)
    if command == "remove":
        return remove_packages(args, engine)
    if command == "update":
        package = find(engine, args.package, args.source, installed=True)
        return follow(args, engine, lambda: engine.update(package.id))
    if command == "upgrade":
        return upgrade_everything(args, engine)
    if command == "changes":
        return emit_changes(args, engine.changes(args.limit))
    if command == "undo":
        return undo_change(args, engine)
    if command == "upgrade-system":
        return follow(args, engine, engine.upgrade_system)
    if command == "import":
        return follow(args, engine, lambda: engine.import_file(args.kind, args.path))
    if command == "permissions":
        return emit(args, engine.permissions(args.package_id))
    if command == "permissions-reset":
        return emit(args, engine.reset_permissions(args.package_id))
    if command == "status":
        return emit(args, engine.transactions.get(args.transaction_id).record().to_dict())
    if command == "cancel":
        return emit(args, {"cancelled": engine.transactions.cancel(args.transaction_id)})
    if command == "history":
        return emit_history(args, engine.transactions.history(args.limit))
    raise NxpmError("invalid-input", "Unknown command.")


def run_privileged(args) -> int:
    """What the root helpers run. Only the helpers pass this far."""

    from nxpm.privileged import serve

    # Handled rather than ignored, so pacman still gets the default handlers. A
    # Ctrl+C or a closed terminal must not stop a transaction half way through.
    for number in (signal.SIGINT, signal.SIGHUP):
        signal.signal(number, lambda _number, _frame: None)

    from nxpm.backends.pacman import PacmanBackend
    from nxpm.engine import ensure_package_manager_idle

    if args.command == "privileged-remove":
        ensure_package_manager_idle()
        PacmanBackend().remove_package(args.package_id, lambda _progress, message: print(message))
        return 0
    if args.command in {"privileged-install-tool", "privileged-remove-tool"}:
        from nxpm.backends.tools import privileged_change

        operation = "install" if args.command == "privileged-install-tool" else "remove"

        def change(progress, cancelled, cancellable) -> None:
            ensure_package_manager_idle()
            code = privileged_change(
                operation, args.package_id, progress=progress, cancelled=cancelled, cancellable=cancellable
            )
            if code != 0:
                raise NxpmError("failed", "pacman could not complete the change.")

        return serve(change)
    names = args.names if args.command == "privileged-install" else []
    change_id = args.change_id if args.command == "privileged-undo" else ""

    def action(progress, cancelled, cancellable) -> None:
        ensure_package_manager_idle()

        def reporter(fraction: float, message: str) -> None:
            progress(fraction, message)

        reporter.cancelled = cancelled
        reporter.cancellable = cancellable
        backend = PacmanBackend()
        if change_id:
            backend.undo(change_id, reporter)
        elif names:
            backend.install_packages(names, reporter)
        else:
            backend.upgrade_system(reporter)

    return serve(action)


# -- finding packages ------------------------------------------------------


def find(engine, text: str, source: str = "", installed: bool = False):
    """The package ``text`` means: an id as given, or the best match for a name."""

    from nxpm.model import Package, parse_package_id

    try:
        parsed, payload = parse_package_id(text)
    except NxpmError:
        pass
    else:
        if source and source != parsed:
            raise NxpmError("invalid-input", "The requested source does not match the package.")
        return Package(id=text, name=payload, source=parsed)
    matches = engine.resolve(text, source=source, installed=installed)
    if matches:
        return matches[0]
    where = "installed" if installed else "available"
    suggestions = []
    if not installed and not source:
        suggestions = [item.name for item in engine.search(text)[:5]]
    hint = f" Did you mean: {', '.join(suggestions)}?" if suggestions else ""
    raise NxpmError("not-found", f"Nothing called {text} is {where}.{hint}")


def confirm(args, question: str, default: bool = True) -> None:
    if args.yes:
        return
    if not sys.stdin.isatty():
        raise NxpmError("invalid-input", "Add -y to do this without being asked.")
    suffix = "[Y/n]" if default else "[y/N]"
    print(f"{question} {suffix} ", end="", file=sys.stderr, flush=True)
    answer = sys.stdin.readline()
    if not answer:
        raise NxpmError("cancelled", "Nothing was changed.")
    answer = answer.strip().casefold()
    if answer in {"y", "yes", "s", "si", "sí"} or (not answer and default):
        return
    raise NxpmError("cancelled", "Nothing was changed.")


def is_id(text: str) -> bool:
    from nxpm.model import parse_package_id

    try:
        parse_package_id(text)
    except NxpmError:
        return False
    return True


def install_packages(args, engine) -> int:
    chosen = [(text, find(engine, text, args.source)) for text in args.packages]
    if args.dry_run:
        rows = []
        for _text, package in chosen:
            rows.extend(engine.preview("install", package.id))
        return emit_packages(args, rows, empty="Nothing to download.", sizes=True)
    records = []
    status = 0
    for text, package in chosen:
        if package.installed and not is_id(text):
            print(f"{package.name} is already installed ({package.source}).", file=sys.stderr)
            continue
        if not is_id(text):
            note = f"{package.name} {package.version} from {package.source}".replace("  ", " ")
            extra = " This also updates the whole system." if package.source == "pacman" else ""
            confirm(args, f"Install {note}?{extra}")
        status, record = run_transaction(args, engine, lambda: engine.install(package.id, args.source))
        records.append(record)
        if status:
            break
    return emit_records(args, records, status)


def remove_packages(args, engine) -> int:
    chosen = [(text, find(engine, text, args.source, installed=True)) for text in args.packages]
    records = []
    status = 0
    for text, package in chosen:
        if not is_id(text):
            confirm(args, f"Remove {package.name} ({package.source})?", default=False)
        status, record = run_transaction(args, engine, lambda: engine.remove(package.id, args.source))
        records.append(record)
        if status:
            break
    return emit_records(args, records, status)


def look_for_updates(engine) -> tuple[list, list[str]]:
    problems: list[str] = []
    updates = engine.list_updates(errors=problems)
    pacman = engine.backends.get("pacman")
    if pacman is not None and not problems and not getattr(pacman, "updates_are_fresh", True):
        problems.append("pacman: could not ask the repositories; comparing with what was last downloaded.")
    warn(problems)
    return updates, problems


def upgrade_everything(args, engine) -> int:
    if args.dry_run:
        return emit_packages(args, engine.preview("upgrade"), empty="No updates found.", sizes=True)
    updates, _problems = look_for_updates(engine)
    if not args.json:
        emit_packages(args, updates, empty="No updates found.")
    if updates:
        confirm(args, f"Apply {len(updates)} update(s)?")
    return follow(args, engine, engine.upgrade_all)


def undo_change(args, engine) -> int:
    plan = engine.plan_undo(args.change_id)
    rows = [(name, new or "-", old or "-") for name, old, new in plan.change.packages]
    if args.dry_run and args.json:
        print(json.dumps({"id": plan.change.id, "packages": plan.change.packages}, indent=2))
        return 0
    if not args.json:
        print(f"Change of {plan.change.time}: {plan.change.summary()}")
        for line in table(("NAME", "NOW", "AFTER UNDOING"), rows):
            print(line)
    if args.dry_run:
        return 0
    confirm(args, "Go back to these versions?", default=False)
    return follow(args, engine, lambda: engine.undo(plan.change.id))


# -- running ---------------------------------------------------------------


def run_transaction(args, engine, start) -> tuple[int, dict]:
    """Start one operation, show its progress and give its exit status."""

    live = sys.stderr.isatty() and not args.json
    shown = {"text": ""}

    def show(record) -> None:
        if record.state != "running":
            return
        text = f"{int(record.progress * 100):3d}%  {record.message}"
        if live:
            width = shutil.get_terminal_size().columns - 1
            print(f"\r{text[:width]:<{width}}", end="", file=sys.stderr, flush=True)
        elif text != shown["text"] and not args.json:
            print(text, file=sys.stderr)
        shown["text"] = text

    def stop(_number, _frame) -> None:
        if not engine.transactions.interrupt():
            print("\nThis step cannot be interrupted safely. Please wait.", file=sys.stderr)

    engine.transactions.add_listener(show)
    previous = signal.signal(signal.SIGINT, stop)
    try:
        transaction = start()
    finally:
        signal.signal(signal.SIGINT, previous)
        engine.transactions.remove_listener(show)
        if live and shown["text"]:
            print("", file=sys.stderr)
    record = transaction.record().to_dict()
    status = {"failed": 1, "cancelled": 130}.get(record["state"], 0)
    return status, record


def follow(args, engine, start) -> int:
    status, record = run_transaction(args, engine, start)
    return emit_records(args, [record], status)


# -- output ----------------------------------------------------------------


def warn(problems: list[str]) -> None:
    for problem in problems:
        print(f"warning: {problem}", file=sys.stderr)


def emit_records(args, records: list[dict], status: int) -> int:
    if args.json:
        if records:
            print(json.dumps(records[0] if len(records) == 1 else records, indent=2, ensure_ascii=False))
        return status
    for record in records:
        mark = {"succeeded": "✓", "failed": "✗", "cancelled": "–"}.get(record["state"], "·")
        stream = sys.stderr if record["state"] == "failed" else sys.stdout
        print(f"{mark} {record['message']}", file=stream)
    return status


def emit_packages(args, packages, empty: str = "No results.", sizes: bool = False) -> int:
    if args.json:
        print(json.dumps([item.to_dict() for item in packages], indent=2, ensure_ascii=False))
        return 0
    if not packages:
        print(empty)
        return 0
    rows = []
    for item in packages:
        version = item.version
        if item.update and item.available_version:
            version = f"{item.version} → {item.available_version}"
        elif not version:
            version = item.available_version
        name = item.name
        if item.installed and not item.update:
            name = f"{name} ✓"
        last = human_size(item.size) if sizes else " ".join(item.summary.split())
        rows.append((name, _clip(version, 32), item.source, last))
    for line in table(("NAME", "VERSION", "SOURCE", "DOWNLOAD" if sizes else "DESCRIPTION"), rows):
        print(line)
    if sizes:
        print(f"Total to download: {human_size(sum(item.size for item in packages))}")
    return 0


def emit_changes(args, changes) -> int:
    if args.json:
        print(json.dumps([
            {"id": item.id, "time": item.time, "completed": item.completed, "packages": item.packages}
            for item in changes
        ], indent=2))
    elif not changes:
        print("pacman has not changed anything yet.")
    else:
        rows = [
            (item.id, item.summary() + ("" if item.completed else " (unfinished)"),
             ", ".join(name for name, _old, _new in item.packages))
            for item in changes
        ]
        for line in table(("ID", "CHANGE", "PACKAGES"), rows):
            print(line)
    return 0


def emit_history(args, entries: list[dict]) -> int:
    if args.json:
        print(json.dumps(entries, indent=2, ensure_ascii=False))
        return 0
    if not entries:
        print("No operations yet.")
        return 0
    rows = [
        (item.get("state", ""), item.get("operation", ""), item.get("package_id", ""), item.get("error", ""))
        for item in entries
    ]
    for line in table(("RESULT", "OPERATION", "PACKAGE", "DETAIL"), rows):
        print(line)
    return 0


def table(headings: tuple, rows: list[tuple]) -> list[str]:
    """Aligned columns. The last one is cut to fit a terminal."""

    fixed = len(headings) - 1
    widths = [max(len(str(row[i])) for row in [headings, *rows]) for i in range(fixed)]
    room = None
    if sys.stdout.isatty() or os.environ.get("COLUMNS"):
        room = max(shutil.get_terminal_size().columns - sum(widths) - 2 * fixed, 20)
    lines = []
    for row in [headings, *rows]:
        cells = [f"{str(row[i]):<{widths[i]}}" for i in range(fixed)]
        last = str(row[fixed])
        lines.append("  ".join([*cells, _clip(last, room) if room else last]).rstrip())
    return lines


def _clip(text: str, width: int) -> str:
    return text if len(text) <= width else text[: width - 1] + "…"


def human_size(size: int) -> str:
    if size <= 0:
        return "-"
    value = float(size)
    for unit in ("B", "KiB", "MiB"):
        if value < 1024:
            return f"{value:.0f} {unit}" if unit == "B" else f"{value:.1f} {unit}"
        value /= 1024
    return f"{value:.1f} GiB"


def emit(args, payload) -> int:
    if args.json:
        print(json.dumps(payload, indent=2, ensure_ascii=False))
    elif isinstance(payload, list):
        if not payload:
            print("No results.")
        for item in payload:
            print(format_row(item))
    elif isinstance(payload, dict):
        for key, value in payload.items():
            print(f"{key}: {value}")
    else:
        print(payload)
    return 0


def format_row(item: dict) -> str:
    if "id" in item and "implemented" in item:
        state = "enabled" if item["enabled"] else "disabled"
        return f"{item['id']:10} {state}: {item['reason']}"
    if "risk" in item and "value" in item:
        return f"{item['risk']:6} {item.get('origin', ''):9} {item.get('kind', '')}={item['value']}"
    return json.dumps(item, ensure_ascii=False)
