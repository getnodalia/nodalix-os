"""Exercise the actual release metadata step without tagging or publishing."""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

import yaml


ROOT = Path(__file__).resolve().parents[1]


class BetaReleaseTests(unittest.TestCase):
    def test_beta_one_builds_an_iso_without_becoming_stable(self):
        jobs = yaml.safe_load((ROOT/'.github/workflows/release.yml').read_text())['jobs']
        step = next(s for s in jobs['test']['steps'] if s.get('id') == 'metadata')
        for tag, stable, installable in [('0.7.0', 'true', 'true'),
                                         ('0.8.0-beta.1', 'false', 'true'),
                                         ('0.8.0-beta.2', 'false', 'false'),
                                         ('0.8.0-beta.3', 'false', 'false'),
                                         ('0.8.0-beta.4', 'false', 'false'),
                                         ('0.8.0-beta.5', 'false', 'false'),
                                         ('0.8.0-rc.1', 'false', 'false')]:
            with self.subTest(tag=tag), tempfile.TemporaryDirectory() as work:
                output = Path(work)/'output'
                (Path(work)/'VERSION').write_text(tag)
                env = dict(os.environ, GITHUB_OUTPUT=str(output), PYTHONPATH=str(ROOT/'tools'),
                           RAW_RELEASE_TAG=tag)
                subprocess.run(['bash', '-eu', '-c', step['run']], cwd=work, env=env,
                               check=True, capture_output=True)
                values = dict(row.split('=', 1) for row in output.read_text().splitlines())
                self.assertEqual(values, dict(release_tag=tag, stable=stable, installable=installable))
        self.assertIn("needs.test.outputs.installable == 'true'", jobs['iso']['if'])
        self.assertIn("needs.iso.result == 'success'", jobs['publish']['if'])
        download = next(s for s in jobs['publish']['steps'] if s.get('with', {}).get('name') == 'nodalix-iso')
        self.assertEqual(download['if'], "needs.test.outputs.installable == 'true'")
