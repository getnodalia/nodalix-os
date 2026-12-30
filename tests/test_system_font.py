import configparser
import json
import re
import subprocess
import unittest
from pathlib import Path
from xml.etree import ElementTree

ROOT = Path(__file__).resolve().parents[1]
RECIPE = ROOT / "packaging/nodalix-fonts/PKGBUILD"
STYLES = ("Light", "Regular", "Medium", "SemiBold", "Bold", "ExtraBold")
SCRIPTS = ("KR", "Arabic", "Armenian")


def recipe_array(name):
    script = f'source "$1"; printf "%s\\n" "${{{name}[@]}}"'
    out = subprocess.run(["bash", "-c", script, "read", str(RECIPE)],
                         check=True, capture_output=True, text=True).stdout
    return out.split()


class SystemFontTests(unittest.TestCase):
    def test_every_style_of_every_family_comes_from_one_pinned_commit(self):
        sources = recipe_array("source")
        sums = recipe_array("sha256sums")
        self.assertEqual(len(sources), len(sums))
        for value in sums:
            self.assertRegex(value, r"^[0-9a-f]{64}$")
        commits = {re.search(r"/foundation/([^/]+)/", url).group(1) for url in sources}
        self.assertEqual(len(commits), 1)
        self.assertRegex(commits.pop(), r"^[0-9a-f]{40}$")
        names = {url.rsplit("/", 1)[1] for url in sources}
        self.assertEqual(len(names), 37 + 6 * len(SCRIPTS) * 2)
        self.assertEqual(len(sources), len(names))
        self.assertIn("OFL.txt", names)
        for family in ("NodaliaArco", "NodaliaArcoTecnica", "NodaliaArcoMono"):
            for style in STYLES:
                italic = "Italic" if style == "Regular" else f"{style}Italic"
                self.assertIn(f"{family}-{style}.ttf", names)
                self.assertIn(f"{family}-{italic}.ttf", names)
        for script in SCRIPTS:
            for family in (f"NodaliaArco{script}", f"NodaliaArcoMono{script}"):
                for style in STYLES:
                    self.assertIn(f"{family}-{style}.ttf", names)

    def test_each_script_is_drawn_by_its_own_nodalia_font_beside_the_one_asked_for(self):
        recipe = RECIPE.read_text()
        conf = ElementTree.fromstring(recipe[recipe.index("<fontconfig>"):recipe.index("</fontconfig>") + 13])
        rules = {}
        for match in conf.iter("match"):
            tests = {t.get("name"): t.findtext("string") for t in match.iter("test")}
            edit = match.find("edit")
            self.assertEqual((edit.get("mode"), edit.get("binding")), ("append", "strong"))
            rules[tests["family"], tests["lang"]] = [s.text for s in edit.iter("string")]
        for family, companion in (("Nodalia Arco", "Nodalia Arco"), ("Nodalia Arco Técnica", "Nodalia Arco"), ("Nodalia Arco Mono", "Nodalia Arco Mono")):
            for lang, script in (("ko", "KR"), ("ar", "Arabic"), ("fa", "Arabic"), ("ku", "Arabic"), ("hy", "Armenian")):
                # Arco first, so the Latin letters and figures of a Korean text stay in it
                self.assertEqual(rules.pop((family, lang)), [family, f"{companion} {script}"])
        self.assertEqual(rules, {})

    def test_the_session_asks_for_a_font_that_every_install_has(self):
        session = configparser.ConfigParser(interpolation=None)
        session.read(ROOT / "gnome/session/90-nodalix.gschema.override")
        interface = session["org.gnome.desktop.interface"]
        self.assertEqual(interface["font-name"], "'Nodalia Arco 11'")
        self.assertEqual(interface["document-font-name"], "'Nodalia Arco 11'")
        self.assertEqual(interface["monospace-font-name"], "'Nodalia Arco Mono 11'")
        gnome = (ROOT / "packaging/nodalix-gnome/PKGBUILD").read_text()
        self.assertIn('"nodalix-fonts"', gnome)
        self.assertIn("nodalix-fonts", (ROOT / "iso/installer/packages.txt").read_text().split())
        self.assertIn('"nodalix-fonts"', (ROOT / "tools/build-iso.py").read_text())
        self.assertIn('makepkg_one "$fonts_dir"', (ROOT / "tools/build-packages.sh").read_text())

    def test_the_release_set_carries_the_version_the_recipe_builds(self):
        components = json.loads((ROOT / "release/components.json").read_text())["components"]
        fonts = [c for c in components if c["package"] == "nodalix-fonts"]
        self.assertEqual(len(fonts), 1)
        self.assertEqual([fonts[0]["version"]], recipe_array("pkgver"))
        self.assertTrue(fonts[0]["required"])


if __name__ == "__main__":
    unittest.main()
