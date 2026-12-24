"""A VM whose Shell stops answering has to say why."""
import ast
import contextlib
import io
from pathlib import Path
import subprocess
import tempfile
import time
import unittest

SOURCE = (Path(__file__).resolve().parents[1] / 'tools/ci-guest-verify.py').read_text()


def load_diagnose():
    # The script verifies a booted guest as soon as it is imported; take the function alone.
    tree = ast.parse(SOURCE)
    body = [node for node in tree.body if isinstance(node, ast.FunctionDef) and node.name == 'diagnose']
    scope = {'subprocess': subprocess, 'time': time, 'Path': Path}
    exec(compile(ast.Module(body, []), 'ci-guest-verify.py', 'exec'), scope)
    return scope['diagnose']


class DiagnosticsTests(unittest.TestCase):
    def test_reports_crashes_and_hung_threads_and_never_raises(self):
        commands = []

        def execute(command, **_):
            commands.append(command)
            if command[0] == 'coredumpctl':
                raise FileNotFoundError('coredumpctl')
            return subprocess.CompletedProcess(command, 1, 'no entries', '')

        with tempfile.TemporaryDirectory() as temp:
            task = Path(temp) / '42/task/43'
            task.mkdir(parents=True)
            (task.parents[1] / 'comm').write_text('gnome-shell\n')
            (task / 'comm').write_text('gmain\n')
            (task / 'stat').write_text('43 (g main) D 1 2\n')
            (task / 'wchan').write_text('futex_wait')
            output = io.StringIO()
            with contextlib.redirect_stdout(output):
                load_diagnose()(execute=execute, pause=lambda _: None, proc=Path(temp))
        self.assertIn('gnome-shell thread 43 gmain D futex_wait', output.getvalue())
        self.assertIn('coredumpctl failed', output.getvalue())
        self.assertEqual({command[0] for command in commands}, {'journalctl', 'coredumpctl'})

    def test_runs_before_the_log_dumps_that_can_raise(self):
        failure = SOURCE[SOURCE.rindex('except Exception:'):]
        self.assertLess(failure.index('diagnose()'), failure.index("run('journalctl'"))


if __name__ == '__main__':
    unittest.main()
