"""Pull requests that cannot affect an installation skip the virtual machines; nothing else does."""
from pathlib import Path
import subprocess
import tempfile
import unittest

import yaml

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / 'tools/ci-scope.sh'


class ScopeTests(unittest.TestCase):
    def scope(self, *paths):
        with tempfile.TemporaryDirectory() as temp:
            def git(*args):
                return subprocess.run(['git', '-C', temp, '-c', 'user.name=t', '-c', 'user.email=t@t', *args],
                                      check=True, capture_output=True, text=True).stdout.strip()
            git('init', '-q')
            git('commit', '-q', '--allow-empty', '-m', 'base')
            base = git('rev-parse', 'HEAD')
            for name in paths:
                path = Path(temp) / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text('x')
            git('add', '-A')
            git('commit', '-q', '--allow-empty', '-m', 'change')
            return subprocess.run(['bash', str(SCRIPT), base], cwd=temp, check=True,
                                  capture_output=True, text=True).stdout.strip()

    def test_documentation_tests_and_app_sources_skip_the_machines(self):
        self.assertEqual(self.scope('docs/a.md', 'tests/test_a.py', 'apps/monitor/src/main.rs', 'README.md'),
                         'installer=false')

    def test_anything_else_runs_them(self):
        for name in ('updater/nodalix-updater', 'packaging/nodalix-gnome/PKGBUILD', 'iso/installer/packages.txt',
                     'tools/ci-clean-install.sh', 'VERSION', '.github/workflows/ci.yml', 'somewhere/new'):
            self.assertEqual(self.scope('docs/a.md', name), 'installer=true', name)

    def test_without_a_base_or_without_changes_they_run(self):
        out = subprocess.run(['bash', str(SCRIPT)], check=True, capture_output=True, text=True).stdout
        self.assertEqual(out.strip(), 'installer=true')
        self.assertEqual(self.scope(), 'installer=true')

    def test_every_machine_job_follows_the_decision(self):
        jobs = yaml.safe_load((ROOT / '.github/workflows/ci.yml').read_text())['jobs']
        for name in ('migrate-024', 'clean-install', 'iso', 'signed-repo', 'upgrade-history'):
            self.assertEqual(jobs[name]['if'], "needs.validate.outputs.installer == 'true'", name)


if __name__ == '__main__':
    unittest.main()
