import hashlib
import json
from pathlib import Path
import subprocess
import unittest
from xml.etree import ElementTree

ROOT = Path(__file__).resolve().parents[1]
WORLD = ROOT / 'packaging/nodalix-fonts-world'


class WorldFonts(unittest.TestCase):
    def test_pins_and_local_assets(self):
        def read_array(key):
            script = 'source "$1"; printf "%s\\n" "${' + key + '[@]}"'
            return subprocess.check_output(
                ['bash', '-c', script, 'read', str(WORLD / 'PKGBUILD')], text=True
            ).splitlines()

        sources, hashes = read_array('source'), read_array('sha256sums')
        self.assertEqual(len(sources), len(hashes))
        self.assertEqual(sum(name.startswith('https://') for name in sources), 5)
        for name, digest in zip(sources, hashes):
            self.assertRegex(digest, r'^[0-9a-f]{64}$')
            if not name.startswith('https://'):
                self.assertEqual(hashlib.sha256((WORLD / name).read_bytes()).hexdigest(), digest)
        self.assertEqual(read_array('pkgver'), ['17.0.1'])

    def test_fallback_is_last_and_only_installed_once(self):
        edit = ElementTree.parse(WORLD / '77-nodalix-world.conf').find('match/edit')
        self.assertEqual(edit.get('mode'), 'append_last')
        self.assertEqual(edit.get('binding'), 'weak')
        self.assertEqual([x.text for x in edit.findall('string')][-2:], ['Unifont', 'Unifont Upper'])
        package = 'nodalix-fonts-world'
        rows = [r for r in json.loads((ROOT / 'release/components.json').read_text())['components']
                if r['package'] == package]
        self.assertEqual([r['version'] for r in rows if r['required']], ['17.0.1'])
        self.assertEqual((ROOT / 'iso/installer/packages.txt').read_text().split().count(package), 1)
        self.assertIn('makepkg_one "$world_dir"', (ROOT / 'tools/build-packages.sh').read_text())
        self.assertIn(package, (ROOT / 'packaging/nodalix-release/PKGBUILD').read_text())
