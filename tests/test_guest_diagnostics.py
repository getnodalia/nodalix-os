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


def portal_script():
    return next(node.value for node in ast.walk(ast.parse(SOURCE))
                if isinstance(node, ast.Constant) and isinstance(node.value, str)
                and "org.freedesktop.portal.Screenshot" in node.value)


class PortalTests(unittest.TestCase):
    def test_screenshot_runs_between_renderer_start_and_login_image_change(self):
        script = portal_script()
        compile(script, 'guest-session', 'exec')
        self.assertLess(script.index('\nwait_renderer()\n'), script.index("'Screenshot',GLib.Variant"))
        self.assertLess(script.index("assert responses and responses[0][0]==0"), script.index("verify_capture(responses"))
        self.assertLess(script.index("verify_capture(responses"), script.index("'SetWallpaper'"))
        self.assertIn('GLib.timeout_add_seconds(90,', script)

    def test_capture_requires_a_local_png_with_dimensions(self):
        tree = ast.parse(portal_script())
        functions = [node for node in tree.body if isinstance(node, ast.FunctionDef)
                     and node.name == 'verify_capture']
        scope = {'Path': Path}
        exec(compile(ast.Module(functions, []), 'guest-session', 'exec'), scope)
        verify = scope['verify_capture']
        head = bytes.fromhex('89504e470d0a1a0a0000000d49484452')
        pixel = bytes.fromhex('0000000100000001')
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / 'screen proof.png'
            path.write_bytes(head + pixel)
            verify(path.as_uri())
            for invalid in [head[:4], head, head + bytes(8), bytes(16) + pixel,
                            head + pixel[:4] + bytes(4), head[:12] + b'junk' + pixel]:
                path.write_bytes(invalid)
                with self.assertRaises(AssertionError):
                    verify(path.as_uri())
            for uri in ['https://example.invalid/a.png', 'file://example.invalid/test', 'file:relative']:
                with self.assertRaises(AssertionError):
                    verify(uri)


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
