import json
import re
import hashlib
import unittest
from pathlib import Path
from xml.etree import ElementTree

ROOT = Path(__file__).resolve().parents[1]
DIR = ROOT / 'packaging/nodalix-emoji'


class EmojiPackageTests(unittest.TestCase):
    def test_release_and_installer_use_pinned_emoji_package(self):
        recipe = (DIR / 'PKGBUILD').read_text()
        commit = re.search(r'^_fonts_commit=([0-9a-f]{40})$', recipe, re.M).group()
        self.assertIn(commit, (ROOT / 'packaging/nodalix-fonts/PKGBUILD').read_text())
        rows = json.loads((ROOT / 'release/components.json').read_text())['components']
        packages = {row['package']: row for row in rows}
        self.assertNotIn('nodalix-fluent-emoji', packages)
        entry = packages['nodalix-emoji']
        self.assertTrue(entry['required'])
        self.assertIn('pkgver=' + entry['version'] + '\n', recipe)
        for name in ['iso/installer/packages.txt', 'tools/build-iso.py',
                     'tools/build-packages.sh', 'packaging/nodalix-release/PKGBUILD']:
            self.assertIn('nodalix-emoji', (ROOT / name).read_text())
        self.assertIn('noto-fonts-cjk', (ROOT / 'iso/installer/packages.txt').read_text())

    def test_fontconfig_and_licence_files_are_pinned(self):
        recipe = (DIR / 'PKGBUILD').read_text()
        self.assertEqual(len(re.findall(r"'[0-9a-f]{64}'", recipe)), 5)
        for name in ['OFL.txt', 'UNICODE-LICENSE.txt', 'NodaliaEmoji-Regular.ttf']:
            self.assertIn('$_raw/' + name, recipe)
        configs = sorted(DIR.glob('*.conf'))
        self.assertEqual(len(configs), 2)
        for p in configs:
            self.assertEqual(ElementTree.parse(p).getroot().tag, 'fontconfig')
            self.assertIn(hashlib.sha256(p.read_bytes()).hexdigest(), recipe)
            self.assertIn('Nodalia Emoji', p.read_text())
