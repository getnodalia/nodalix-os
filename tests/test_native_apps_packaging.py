import re
import unittest
from pathlib import Path
from tools.versioning import to_pkgver

ROOT = Path(__file__).resolve().parents[1]
PKGBUILD = (ROOT / "packaging/nodalix-native-apps/PKGBUILD").read_text(encoding="utf-8")


def package_function(name):
    match = re.search(rf"^package_{name}\(\) \{{\n(.*?)^\}}\n", PKGBUILD, re.M | re.S)
    assert match, f"package_{name}() is missing"
    return match.group(1)


# package suffix: (directory under apps/, desktop id)
NEW_APPS = {
    "terminal": ("terminal", "os.nodalix.Terminal"),
    "vista": ("vista", "os.nodalix.Vista"),
    "calculator": ("calculadora", "os.nodalix.Calculator"),
    "editor": ("editor", "os.nodalix.Editor"),
    "screenshot": ("capturas", "os.nodalix.Screenshot"),
    "calendar": ("calendario", "os.nodalix.Calendar"),
    "reminders": ("recordatorios", "os.nodalix.Reminders"),
    "notes": ("notas", "os.nodalix.Notes"),
    "weather": ("tiempo", "os.nodalix.Weather"),
    "maps": ("mapas", "os.nodalix.Maps"),
}


class NativeAppsPackagingTests(unittest.TestCase):
    def test_one_source_builds_every_app_package(self):
        self.assertIn("pkgbase=nodalix-native-apps", PKGBUILD)
        self.assertRegex(
            PKGBUILD,
            r"pkgname=\(nodalix-ajustes nodalix-monitor nodalix-archivador nodalix-terminal nodalix-vista\s+"
            r"nodalix-calculator nodalix-editor nodalix-screenshot nodalix-calendar\s+"
            r"nodalix-reminders nodalix-notes nodalix-weather nodalix-maps\)",
        )
        self.assertEqual(PKGBUILD.count("cargo build"), 1)
        self.assertIn("cargo build --frozen --release", PKGBUILD)
        self.assertIn("cargo fetch --locked", PKGBUILD)

    def test_version_follows_the_workspace(self):
        workspace = (ROOT / "apps/Cargo.toml").read_text(encoding="utf-8")
        wanted = re.search(r'^version = "(.+)"$', workspace, re.M).group(1)
        self.assertEqual(wanted, (ROOT / "VERSION").read_text().strip())
        self.assertEqual(re.search(r"^pkgver=(.+)$", PKGBUILD, re.M).group(1), to_pkgver(wanted))

    def test_each_app_replaces_the_gnome_package_and_keeps_its_name_working(self):
        cases = {
            "ajustes": ("gnome-control-center", "nodalix-control-center", "gnome-control-center", "org.gnome.Settings.desktop"),
            "monitor": ("gnome-system-monitor", "gnome-system-monitor", "gnome-system-monitor", "org.gnome.SystemMonitor.desktop"),
            "archivador": ("nautilus", "nautilus", "nautilus", "org.gnome.Nautilus.desktop"),
        }
        for app, (provided, replaced, command, desktop) in cases.items():
            body = package_function(f"nodalix-{app}")
            self.assertRegex(body, rf'provides=\("{provided}=')
            self.assertIn(f'"{provided}"', body.split("conflicts=")[1].split("\n")[0])
            self.assertIn(f'"{replaced}"', body.split("replaces=")[1].split("\n")[0])
            self.assertIn(f"_launcher {command} nodalix-", body)
            if desktop:
                self.assertIn(desktop, body)

    def test_settings_can_be_started_by_d_bus_activation(self):
        self.assertIn("os.nodalix.Settings.service", package_function("nodalix-ajustes"))

    def test_settings_keeps_the_overview_search(self):
        body = package_function("nodalix-ajustes")
        self.assertIn("org.gnome.Settings.search-provider.ini", body)
        self.assertIn("org.gnome.Settings.SearchProvider.service", body)

    def test_archivador_answers_show_in_folder(self):
        body = package_function("nodalix-archivador")
        self.assertIn("org.freedesktop.FileManager1.service", body)
        self.assertIn("--gapplication-service", body)

    def test_archivador_is_the_file_chooser(self):
        body = package_function("nodalix-archivador")
        data = ROOT / "apps/archivador/data"
        portal = (data / "nodalix.portal").read_text(encoding="utf-8")
        backend = re.search(r"^DBusName=(.+)$", portal, re.M).group(1)
        self.assertIn("Interfaces=org.freedesktop.impl.portal.FileChooser\n", portal)
        self.assertIn('"$pkgdir/usr/share/xdg-desktop-portal/portals/nodalix.portal"', body)
        # The backend's own name, and Nautilus's, which xdg-desktop-portal-gnome delegates to.
        source = (ROOT / "apps/archivador/crates/archivador/src/portal.rs").read_text(encoding="utf-8")
        for name in (backend, "org.gnome.Nautilus"):
            service = (data / f"{name}.service").read_text(encoding="utf-8")
            self.assertIn(f"Name={name}\n", service)
            self.assertIn("Exec=/usr/bin/nodalix-archivador --portal\n", service)
            self.assertIn(name, body)
            self.assertIn(f'"{name}"', source)
        self.assertIn('"$pkgdir/usr/share/dbus-1/services/$service.service"', body)

    def test_the_session_picks_archivador_to_choose_files(self):
        portals = (ROOT / "gnome/session/gnome-portals.conf").read_text(encoding="utf-8")
        self.assertIn("org.freedesktop.impl.portal.FileChooser=nodalix;gnome;gtk;\n", portals)
        environment = (ROOT / "gnome/session/file-chooser.conf").read_text(encoding="utf-8")
        self.assertIn("\nGTK_USE_PORTAL=1\n", environment)
        shell = (ROOT / "packaging/nodalix-gnome/PKGBUILD").read_text(encoding="utf-8")
        self.assertIn("gnome/session/file-chooser.conf", shell)

    def test_archivador_is_the_default_file_manager(self):
        body = package_function("nodalix-archivador")
        self.assertIn("/etc/xdg/mimeapps.list", body)
        # gnome-session owns /usr/share/applications/gnome-mimeapps.list: shipping it breaks installs.
        self.assertNotIn('"$pkgdir/usr/share/applications/gnome-mimeapps.list"', body)
        self.assertNotIn("libnautilus-extension", body.split("conflicts=")[1].split("\n")[0])
        self.assertIn("inode/directory=os.nodalix.Archivador.desktop", body)
        self.assertIn("org.gnome.Nautilus.desktop", body)
        # The hidden Nautilus alias must not claim any MIME type.
        self.assertIn("MimeType", body.split("org.gnome.Nautilus.desktop")[0].split("sed -e")[-1])

    def test_nodalix_terminal_is_the_distribution_default_terminal(self):
        body = package_function("nodalix-terminal")
        # A distribution default: lower than what an administrator or the person lists, and in a
        # place no other package or hand-written file is likely to hold.
        self.assertIn('"$pkgdir/usr/share/xdg-terminal-exec/gnome-xdg-terminals.list"', body)
        listed = body.split("<<'TERMINALS'\n")[1].split("\nTERMINALS")[0].splitlines()
        self.assertEqual(listed, ["os.nodalix.Terminal.desktop", "com.mitchellh.ghostty.desktop"])

    def test_vista_opens_what_the_gnome_viewers_opened(self):
        desktop = (ROOT / "apps/vista/data/os.nodalix.Vista.desktop").read_text(encoding="utf-8")
        claimed = re.search(r"^MimeType=(.+)$", desktop, re.M).group(1).split(";")
        defaults = package_function("nodalix-archivador")
        for mime in ("video/quicktime", "video/x-msvideo", "video/mpeg", "video/ogg", "video/3gpp",
                     "video/x-flv", "audio/mp4", "audio/aac", "audio/x-m4a", "audio/opus",
                     "audio/x-vorbis+ogg", "image/vnd.microsoft.icon", "image/heic", "image/x-tga"):
            with self.subTest(mime=mime):
                self.assertIn(mime, claimed)
                self.assertIn(f"{mime}=os.nodalix.Vista.desktop\n", defaults)

    def test_vista_draws_pdf_thumbnails(self):
        body = package_function("nodalix-vista")
        self.assertIn('"$pkgdir/usr/lib/nodalix/pdf-thumbnail"', body)
        self.assertIn('"$pkgdir/usr/share/thumbnailers/nodalix-pdf.thumbnailer"', body)
        self.assertIn('"poppler"', body)
        entry = (ROOT / "apps/vista/data/nodalix-pdf.thumbnailer").read_text(encoding="utf-8")
        self.assertIn("Exec=/usr/lib/nodalix/pdf-thumbnail %s %i %o\n", entry)
        self.assertNotIn("papers", package_function("nodalix-archivador"))

    def test_vista_depends_on_what_it_draws_and_plays_with(self):
        body = package_function("nodalix-vista")
        depends = body.split("depends=(")[1].split(")")[0].split()
        for package in ("gdk-pixbuf2", "libheif", "gstreamer", "gst-plugins-base",
                        "gst-plugins-good", "gst-libav", "ffmpeg", "libglvnd", "wayland"):
            with self.subTest(package=package):
                self.assertIn(f'"{package}"', depends)
        # Built with Nodalia UI: no GTK widgets, so no GTK to pull in.
        self.assertNotIn('"gtk4"', depends)
        self.assertIn("_nui_licenses", body)
        self.assertIn("LICENSE-syntax-definitions.md", body)
        build = (ROOT / "tools/ci-build-gnome.sh").read_text(encoding="utf-8").split()
        for package in ("gstreamer", "gst-plugins-base-libs"):
            self.assertIn(package, build)

    def test_archivador_pulls_in_what_nodalia_ui_loads(self):
        body = package_function("nodalix-archivador")
        depends = body.split("depends=(")[1].split(")")[0].split()
        for package in ("gdk-pixbuf2", "librsvg", "libglvnd", "wayland", "libxkbcommon", "adwaita-fonts"):
            with self.subTest(package=package):
                self.assertIn(f'"{package}"', depends)
        self.assertNotIn('"gtk4"', depends)
        self.assertIn("_nui_licenses", body)

    def test_every_package_ships_the_ndl_license(self):
        for app in ("ajustes", "monitor", "archivador", *NEW_APPS):
            self.assertIn("_licenses", package_function(f"nodalix-{app}"))
        self.assertIn("LICENSE-NDL", PKGBUILD)

    def test_the_new_apps_are_installed_beside_their_gnome_counterparts(self):
        for app, (directory, desktop) in NEW_APPS.items():
            body = package_function(f"nodalix-{app}")
            self.assertIn(f"_app nodalix-{app} {directory} {desktop}\n", body)
            self.assertNotIn("replaces=", body)
            self.assertNotIn("conflicts=", body)
            entry = (ROOT / f"apps/{directory}/data/{desktop}.desktop").read_text(encoding="utf-8")
            self.assertRegex(entry, rf"(?m)^Exec=nodalix-{app}( %[FU])?$")
            self.assertIn(f"-p nodalix-{app}", PKGBUILD)

    def test_every_default_is_a_type_the_app_says_it_opens(self):
        heredoc = package_function("nodalix-archivador").split("<<'MIME'\n")[1].split("\nMIME\n")[0]
        defaults = dict(line.split("=", 1) for line in heredoc.splitlines()[1:])
        for app in ("vista", "editor", "calendar", "maps"):
            directory, desktop = NEW_APPS[app]
            entry = (ROOT / f"apps/{directory}/data/{desktop}.desktop").read_text(encoding="utf-8")
            opens = set(re.search(r"(?m)^MimeType=(.*)$", entry).group(1).strip(";").split(";"))
            chosen = {kind for kind, handler in defaults.items() if handler == f"{desktop}.desktop"}
            self.assertTrue(chosen)
            self.assertLessEqual(chosen, opens)
        # Plain text is the Editor's, though Vista can show it too.
        self.assertEqual(defaults["text/plain"], "os.nodalix.Editor.desktop")

    def test_the_session_and_the_release_set_carry_every_app(self):
        session = (ROOT / "packaging/nodalix-gnome/PKGBUILD").read_text(encoding="utf-8")
        components = (ROOT / "release/components.json").read_text(encoding="utf-8")
        installed = (ROOT / "iso/installer/packages.txt").read_text(encoding="utf-8").split()
        iso = (ROOT / "tools/build-iso.py").read_text(encoding="utf-8")
        for app in NEW_APPS:
            package = f"nodalix-{app}"
            self.assertIn(f'"{package}"', session)
            self.assertIn(f'"package": "{package}"', components)
            self.assertIn(package, installed)
            self.assertIn(f'"{package}",', iso)

    def test_build_script_builds_it_into_the_release_set(self):
        script = (ROOT / "tools/build-packages.sh").read_text(encoding="utf-8")
        self.assertIn('makepkg_one "$native_dir"', script)
        self.assertIn('native_dir="$workdir/nodalix-native-apps"', script)
        self.assertIn("--skip-control-center", script)
        self.assertIn("rust", (ROOT / "tools/ci-build-gnome.sh").read_text(encoding="utf-8").split())


if __name__ == "__main__":
    unittest.main()
