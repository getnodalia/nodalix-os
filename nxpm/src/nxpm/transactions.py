"""One transaction queue.

Pending work can always be cancelled. Running work can be cancelled only while
it says so, which in practice means while it is still downloading. With a
history file, finished operations survive the process, so the CLI and the
service see the same history, and they never change software at the same time.
"""

from __future__ import annotations

import fcntl
import json
import logging
import os
import threading
import uuid
from collections.abc import Callable
from contextlib import contextmanager
from pathlib import Path

from nxpm.errors import NxpmError
from nxpm.model import TransactionRecord

log = logging.getLogger(__name__)
Runner = Callable[["Transaction", "TransactionManager"], None]
TERMINAL = {"succeeded", "failed", "cancelled"}
HISTORY_LIMIT = 200


class Transaction:
    def __init__(self, operation: str, package_id: str, source: str) -> None:
        self.id = uuid.uuid4().hex
        self.operation = operation
        self.package_id = package_id
        self.source = source
        self.state = "pending"
        self.progress = 0.0
        self.message = "Waiting"
        self.error = ""
        self.error_code = ""
        self.cancellable = True
        self.cancel_requested = False
        # Set by a running operation while stopping it is harmless.
        self.interruptible = False
        self.cancel_event = threading.Event()

    def record(self) -> TransactionRecord:
        return TransactionRecord(
            id=self.id,
            operation=self.operation,
            package_id=self.package_id,
            source=self.source,
            state=self.state,
            progress=self.progress,
            message=self.message,
            error=self.error,
            error_code=self.error_code,
            cancellable=(self.cancellable and self.state == "pending")
            or (self.interruptible and self.state == "running"),
        )

    @classmethod
    def from_record(cls, data: dict) -> "Transaction":
        transaction = cls(str(data.get("operation", "")), str(data.get("package_id", "")), str(data.get("source", "")))
        transaction.id = str(data.get("id", ""))
        transaction.state = str(data.get("state", "failed"))
        transaction.progress = float(data.get("progress") or 0.0)
        transaction.message = str(data.get("message", ""))
        transaction.error = str(data.get("error", ""))
        transaction.error_code = str(data.get("error_code", ""))
        transaction.cancellable = False
        return transaction


class TransactionManager:
    def __init__(self, history_file: Path | None = None) -> None:
        self._items: dict[str, Transaction] = {}
        self._queue: list[tuple[Transaction, Runner]] = []
        self._active: str | None = None
        self._listeners: list[Callable[[Transaction], None]] = []
        self._lock = threading.Lock()
        self._history: list[dict] = []
        self.history_file = history_file
        self.defer = False

    @property
    def persistent(self) -> bool:
        return self.history_file is not None

    def add_listener(self, listener: Callable[[Transaction], None]) -> None:
        self._listeners.append(listener)

    def remove_listener(self, listener: Callable[[Transaction], None]) -> None:
        if listener in self._listeners:
            self._listeners.remove(listener)

    def submit(self, operation: str, package_id: str, source: str, runner: Runner) -> Transaction:
        transaction = Transaction(operation, package_id, source)
        with self._lock:
            self._items[transaction.id] = transaction
            self._queue.append((transaction, runner))
        self._emit(transaction)
        if self.defer:
            from gi.repository import GLib

            # Keep the GLib/D-Bus loop responsive: run the transaction body on a
            # worker thread and only marshal status updates back onto the loop.
            def _start_worker() -> bool:
                threading.Thread(target=self.pump, name="nxpm-transaction", daemon=True).start()
                return False

            GLib.idle_add(_start_worker)
        else:
            self.pump()
        return transaction

    def busy(self) -> bool:
        with self._lock:
            return self._active is not None or bool(self._queue)

    def active(self) -> list[dict]:
        """The running operation and the ones waiting behind it, in order."""

        with self._lock:
            running = [self._items[self._active]] if self._active in self._items else []
            waiting = [item for item, _runner in self._queue]
        return [item.record().to_dict() for item in running + waiting]

    def interrupt(self) -> bool:
        """Ask the running operation to stop. Lock-free, so a signal handler may call it."""

        transaction = self._items.get(self._active) if self._active else None
        if transaction is None or not transaction.interruptible:
            return False
        transaction.cancel_requested = True
        transaction.cancel_event.set()
        return True

    def get(self, transaction_id: str) -> Transaction:
        with self._lock:
            transaction = self._items.get(transaction_id)
        if transaction is not None:
            return transaction
        for entry in self.history(HISTORY_LIMIT):
            if entry.get("id") == transaction_id:
                return Transaction.from_record(entry)
        raise NxpmError("not-found", "That operation does not exist.")

    def cancel(self, transaction_id: str) -> bool:
        with self._lock:
            transaction = self._items.get(transaction_id)
            if transaction is None:
                raise NxpmError("not-found", "That operation does not exist.")
            if transaction.state == "running" and transaction.interruptible:
                transaction.cancel_requested = True
                transaction.cancel_event.set()
                transaction.message = "Cancelling…"
                stopping = True
                cancelled_now = False
            elif transaction.state == "running":
                transaction.message = "This operation can no longer be cancelled safely."
                stopping = cancelled_now = False
            elif transaction.state != "pending":
                stopping = cancelled_now = False
            else:
                transaction.cancel_requested = True
                transaction.cancel_event.set()
                transaction.state = "cancelled"
                transaction.cancellable = False
                transaction.message = "Cancelled before it started."
                self._queue = [item for item in self._queue if item[0].id != transaction.id]
                stopping = cancelled_now = True
        self._emit(transaction)
        if cancelled_now:
            self._remember(transaction)
        return stopping

    def history(self, limit: int = 50) -> list[dict]:
        if limit < 0:
            limit = 0
        if self.persistent:
            return self._read_history()[:limit]
        with self._lock:
            return list(self._history[:limit])

    def pump(self) -> None:
        with self._lock:
            if self._active is not None or not self._queue:
                return
            transaction, runner = self._queue.pop(0)
            if transaction.state == "cancelled":
                should_continue = True
                runner = None
            else:
                self._active = transaction.id
                transaction.state = "running"
                transaction.cancellable = False
                transaction.message = "Running"
                should_continue = False
        if runner is None:
            if should_continue:
                self.pump()
            return
        self._emit(transaction)
        try:
            with self._exclusive(transaction):
                runner(transaction, self)
        except NxpmError as exc:
            if exc.code == "cancelled":
                transaction.state = "cancelled"
                transaction.message = exc.message
            else:
                self._fail(transaction, exc.code, exc.message)
        except Exception as exc:
            self._fail(transaction, "failed", str(exc))
        else:
            if transaction.cancel_requested and transaction.state == "running" and transaction.progress < 1.0:
                transaction.state = "cancelled"
                transaction.message = "Cancelled."
            elif transaction.state == "running":
                transaction.state = "succeeded"
                transaction.progress = 1.0
                transaction.message = transaction.message or "Finished"
        finally:
            transaction.interruptible = False
            # Stay busy until the result is recorded: an idle service must not
            # exit between finishing a transaction and remembering it.
            self._emit(transaction)
            self._remember(transaction)
            with self._lock:
                self._active = None
            self.pump()

    def publish(self, transaction: Transaction) -> None:
        self._emit(transaction)

    @staticmethod
    def _fail(transaction: Transaction, code: str, message: str) -> None:
        transaction.state = "failed"
        transaction.error = message
        transaction.error_code = code
        transaction.message = message

    @contextmanager
    def _exclusive(self, transaction: Transaction):
        """One change at a time across the service and the CLI."""

        if not self.persistent:
            yield
            return
        path = self.history_file.with_name("transaction.lock")
        try:
            path.parent.mkdir(parents=True, exist_ok=True)
            handle = path.open("a+")
        except OSError as exc:
            # A lock file left by another user must not block every change;
            # pacman and Flatpak still keep their own locks.
            log.warning("Cannot take the operation lock: %s", exc)
            yield
            return
        with handle:
            waiting = False
            while True:
                try:
                    fcntl.flock(handle.fileno(), fcntl.LOCK_EX | fcntl.LOCK_NB)
                    break
                except BlockingIOError:
                    if not waiting:
                        waiting = True
                        transaction.interruptible = True
                        transaction.message = "Waiting for another NXPM operation"
                        self._emit(transaction)
                    if transaction.cancel_event.wait(0.3):
                        raise NxpmError("cancelled", "Cancelled before it started.") from None
            transaction.interruptible = False
            try:
                yield
            finally:
                fcntl.flock(handle.fileno(), fcntl.LOCK_UN)

    def _emit(self, transaction: Transaction) -> None:
        listeners = list(self._listeners)
        # Capture state now: deferred GLib callbacks must not observe later
        # mutations from the worker thread as if they were earlier updates.
        snapshot = transaction.record()

        def notify() -> bool:
            for listener in listeners:
                try:
                    listener(snapshot)
                except Exception:
                    log.exception("Transaction listener failed")
            return False

        if self.defer and threading.current_thread() is not threading.main_thread():
            from gi.repository import GLib

            GLib.idle_add(notify)
        else:
            notify()

    def _remember(self, transaction: Transaction) -> None:
        if transaction.state not in TERMINAL:
            return
        entry = transaction.record().to_dict()
        with self._lock:
            self._history.insert(0, entry)
            del self._history[HISTORY_LIMIT:]
        if self.persistent:
            try:
                self._write_history(entry)
            except OSError:
                log.exception("The operation history could not be saved")

    def _read_history(self) -> list[dict]:
        try:
            data = json.loads(self.history_file.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError, UnicodeError):
            return []
        return [item for item in data if isinstance(item, dict)] if isinstance(data, list) else []

    def _write_history(self, entry: dict) -> None:
        path = self.history_file
        path.parent.mkdir(parents=True, exist_ok=True)
        with path.with_name(path.name + ".lock").open("a+") as lock:
            fcntl.flock(lock.fileno(), fcntl.LOCK_EX)
            entries = [entry, *self._read_history()][:HISTORY_LIMIT]
            temporary = path.with_name(path.name + ".tmp")
            temporary.write_text(json.dumps(entries, ensure_ascii=False) + "\n", encoding="utf-8")
            os.replace(temporary, path)
