"""The line protocol between the root helpers and the session process.

The helper prints ``@nxpm`` lines on its standard output; the session asks it
to cancel by writing ``cancel`` to its standard input. The helper keeps working
if the session goes away, so a closed window never leaves a half-done update.
"""

from __future__ import annotations

import collections
import subprocess
import sys
import threading

from nxpm.errors import NxpmError

_PREFIX = "@nxpm "
_CANCELLED_EXIT = 3


def serve(action, stdin=None, stdout=None) -> int:
    """Run ``action(progress, cancelled, cancellable)`` inside a root helper."""

    stdin = stdin or sys.stdin
    stdout = stdout or sys.stdout
    cancelled = threading.Event()

    def say(text: str) -> None:
        try:
            stdout.write(_PREFIX + text + "\n")
            stdout.flush()
        except (OSError, ValueError):
            # The session is gone. The work goes on.
            pass

    def listen() -> None:
        try:
            for line in stdin:
                if line.strip() == "cancel":
                    cancelled.set()
        except (OSError, ValueError):
            pass

    threading.Thread(target=listen, daemon=True).start()
    try:
        action(
            lambda fraction, message: say(f"progress {fraction:.3f} {_one_line(message)}"),
            cancelled,
            lambda flag: say(f"cancellable {int(flag)}"),
        )
    except NxpmError as exc:
        say(f"error {exc.code} {_one_line(exc.message)}")
        return _CANCELLED_EXIT if exc.code == "cancelled" else 1
    except Exception as exc:
        say(f"error failed {_one_line(str(exc))}")
        return 1
    return 0


def run_helper(argv: list[str], progress, popen=subprocess.Popen) -> None:
    """Start a helper and follow it. ``progress`` is an engine ``Progress``."""

    try:
        process = popen(
            argv,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            errors="replace",
        )
    except OSError as exc:
        raise NxpmError("failed", f"The administrator helper could not start: {exc}") from exc
    finished = threading.Event()

    def forward_cancel() -> None:
        while not finished.wait(0.2):
            if progress.cancelled.is_set():
                try:
                    process.stdin.write("cancel\n")
                    process.stdin.flush()
                except (OSError, ValueError):
                    pass
                return

    watcher = threading.Thread(target=forward_cancel, daemon=True)
    watcher.start()
    error: NxpmError | None = None
    tail: collections.deque[str] = collections.deque(maxlen=20)
    try:
        for line in process.stdout:
            line = line.rstrip("\n")
            if not line.startswith(_PREFIX):
                tail.append(line)
                continue
            kind, _, rest = line[len(_PREFIX):].partition(" ")
            if kind == "progress":
                fraction, _, message = rest.partition(" ")
                try:
                    progress(float(fraction), message)
                except ValueError:
                    pass
            elif kind == "cancellable":
                progress.cancellable(rest == "1")
            elif kind == "error":
                code, _, message = rest.partition(" ")
                error = NxpmError(code, message)
        status = process.wait()
    finally:
        finished.set()
        watcher.join()
        progress.cancellable(False)
        for stream in (process.stdin, process.stdout):
            try:
                stream.close()
            except OSError:
                pass
    if status == 0:
        return
    if error is not None:
        raise error
    detail = "\n".join(tail).strip()
    # pkexec answers 126 when the dialog is dismissed and 127 when not authorized.
    if status in (126, 127):
        raise NxpmError("authorization-required", detail or "Authorization was not granted.")
    raise NxpmError("failed", detail or f"The administrator helper stopped with status {status}.")


def _one_line(text: str) -> str:
    return " ".join(str(text).split())[:600]
