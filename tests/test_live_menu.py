"""Generate real boot entries from a small Archiso releng profile."""
import re
import runpy
import tempfile
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
add_live = runpy.run_path(str(ROOT / "tools/build-iso.py"))["add_live_boot_entries"]

KERNEL = "/%INSTALL_DIR%/boot/%ARCH%/vmlinuz-linux"
INITRD = "/%INSTALL_DIR%/boot/%ARCH%/initramfs-linux.img"
MEDIA = "archisobasedir=%INSTALL_DIR% archisosearchuuid=%ARCHISO_UUID%"
ARGS = f"{MEDIA} %KERNEL_PARAMS%"
EFI = f"""title    Nodalix OS install medium (%ARCH%, UEFI)
sort-key 01
linux    {KERNEL}
initrd   {INITRD}
options  {ARGS}
"""
BIOS = f"""LABEL arch
TEXT HELP
Install the operating system.
ENDTEXT
MENU LABEL Nodalix OS install medium (%ARCH%, BIOS)
LINUX {KERNEL}
INITRD {INITRD}
APPEND {ARGS}
"""
SPEECH = f"""# Accessibility boot option
LABEL archspeech
MENU LABEL Nodalix OS with ^speech
LINUX {KERNEL}
INITRD {INITRD}
APPEND {MEDIA} accessibility=on %KERNEL_PARAMS%
"""


class LiveMenuTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name) / "profile"
        loader = self.root / "efiboot/loader"
        self.efi = loader / "entries/01-archiso-linux.conf"
        self.live = self.efi.with_name("01-nodalix-live.conf")
        self.bios = self.root / "syslinux/archiso_sys-linux.cfg"
        self.unchanged = {
            loader / "loader.conf": "timeout 15\ndefault 01-archiso-linux.conf\nbeep on\n",
            self.efi: EFI,
            self.efi.with_name("02-archiso-speech-linux.conf"):
                EFI.replace("sort-key 01", "sort-key 02").replace("medium", "medium with speech")
                .replace(MEDIA, MEDIA + " accessibility=on"),
            self.bios.with_name("archiso_sys.cfg"):
                "DEFAULT arch\nTIMEOUT 150\nINCLUDE archiso_sys-linux.cfg\n",
            self.root / "grub/grub.cfg": "set default=0\n",
        }
        for path, text in self.unchanged.items():
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text)
        self.bios.write_text(BIOS + "\n" + SPEECH)

    def test_only_the_second_choice_requests_the_live_desktop(self):
        add_live(self.root)
        for path, text in self.unchanged.items():
            self.assertEqual(path.read_text(), text, path)
        live = self.live.read_text()
        self.assertEqual([line.split() for line in live.splitlines()], [
            ["title", "Probar", "Nodalix", "sin", "instalar"],
            ["sort-key", "01-live"],
            ["linux", KERNEL],
            ["initrd", INITRD],
            ["options", "nodalix.mode=desktop", *ARGS.split()],
        ])
        bios = self.bios.read_text()
        self.assertEqual(re.findall(r"^LABEL (.+)$", bios, re.M),
                         ["arch", "nodalix-live", "archspeech"])
        self.assertTrue(bios.startswith(BIOS))
        self.assertTrue(bios.endswith(SPEECH))
        entry = bios[len(BIOS):-len(SPEECH)]
        self.assertIn("MENU LABEL Probar Nodalix sin instalar\n", entry)
        self.assertRegex(entry, r"(?ms)^TEXT HELP\n.+?^ENDTEXT$")
        self.assertNotIn("Install the operating system", entry)
        self.assertEqual(re.findall(r"^(?:LINUX|INITRD|APPEND) .+$", entry, re.M), [
            f"LINUX {KERNEL}", f"INITRD {INITRD}", f"APPEND nodalix.mode=desktop {ARGS}",
        ])

    def test_padded_title_and_tab_separated_next_label(self):
        padded = EFI.replace("title    ", "title" + " \t" * 32768)
        speech = SPEECH.replace("LABEL archspeech", "LABEL\tarchspeech")
        self.efi.write_text(padded)
        self.bios.write_text(BIOS + "\n" + speech)
        add_live(self.root)
        self.assertEqual(self.efi.read_text(), padded)
        self.assertEqual(self.live.read_text().splitlines()[0],
                         "title    Probar Nodalix sin instalar")
        menu = self.bios.read_text()
        self.assertTrue(menu.startswith(BIOS))
        self.assertTrue(menu.endswith(speech))
        self.assertEqual(menu.count("nodalix.mode=desktop"), 1)

    def test_last_bios_entry_without_trailing_newline(self):
        self.bios.write_text(SPEECH + BIOS.rstrip("\n"))
        add_live(self.root)
        menu = self.bios.read_text()
        self.assertTrue(menu.startswith(SPEECH + BIOS + "\nLABEL nodalix-live\n"))
        self.assertTrue(menu.endswith("APPEND nodalix.mode=desktop " + ARGS))

    def test_malformed_templates_leave_both_menus_untouched(self):
        original = self.bios.read_text()
        for path, old, new in [
            (self.efi, "sort-key 01", "sort-key 03"),
            (self.efi, "title ", "title duplicate\ntitle "),
            (self.efi, "options ", "options duplicate\noptions "),
            (self.efi, "linux ", "# linux "),
            (self.efi, "initrd ", "# initrd "),
            (self.efi, ARGS, "quiet"),
            (self.efi, ARGS, ARGS + " nodalix.mode=desktop"),
            (self.bios, "LABEL arch\n", "LABEL other\n"),
            (self.bios, "MENU LABEL ", "MENU TITLE "),
            (self.bios, INITRD, "/missing.img"),
            (self.bios, "LINUX ", "# LINUX "),
            (self.bios, "APPEND ", "# APPEND "),
            (self.bios, ARGS, ARGS + " accessibility=on"),
            (self.bios, ARGS, ARGS + "\nAPPEND quiet"),
            (self.bios, SPEECH, BIOS + SPEECH),
            (self.bios, SPEECH, "LABEL nodalix-live\n" + SPEECH),
            (self.bios, SPEECH, "LABEL\tnodalix-live\n" + SPEECH),
            (self.bios, SPEECH, "LABEL  arch\n" + SPEECH),
            (self.bios, SPEECH, "  label arch\n" + SPEECH),
        ]:
            with self.subTest(path=path.name, old=old, new=new):
                text = path.read_text()
                changed = text.replace(old, new, 1)
                self.assertNotEqual(changed, text)
                path.write_text(changed)
                try:
                    with self.assertRaises(ValueError):
                        add_live(self.root)
                    self.assertFalse(self.live.exists())
                    self.assertEqual(self.efi.read_text(), changed if path == self.efi else EFI)
                    self.assertEqual(self.bios.read_text(), changed if path == self.bios else original)
                finally:
                    self.efi.write_text(EFI)
                    self.bios.write_text(original)
                    self.live.unlink(missing_ok=True)

    def test_rejects_missing_and_linked_templates_or_parent_directories(self):
        for path in (self.efi, self.bios, self.efi.parent, self.bios.parent):
            with self.subTest(path=path.name):
                outside = path.rename(self.root.parent / path.name)
                try:
                    with self.assertRaises(ValueError):
                        add_live(self.root)
                    path.symlink_to(outside)
                    with self.assertRaises(ValueError):
                        add_live(self.root)
                    self.assertFalse(self.live.exists())
                    self.assertEqual(self.bios.read_text(), BIOS + "\n" + SPEECH)
                    self.assertEqual(self.efi.read_text(), EFI)
                finally:
                    if path.is_symlink():
                        path.unlink()
                    outside.rename(path)

    def test_live_entry_never_overwrites_an_existing_file_or_link(self):
        other = self.root.parent / "other.conf"
        other.write_text("untouched")
        for linked in (False, True):
            with self.subTest(linked=linked):
                if linked:
                    self.live.symlink_to(other)
                else:
                    self.live.write_text("untouched")
                with self.assertRaises((ValueError, FileExistsError)):
                    add_live(self.root)
                self.assertEqual(self.live.read_text(), "untouched")
                self.assertEqual(self.live.is_symlink(), linked)
                self.assertEqual(self.bios.read_text(), BIOS + "\n" + SPEECH)
                self.live.unlink()
