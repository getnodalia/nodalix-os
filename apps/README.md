# Native Nodalix apps

Apps written for Nodalix OS in Rust with the
[Nodalia Design Language](https://github.com/getnodalia/nodalia-design), so that every core app
looks and behaves the same. They are moving from GTK 4 (`nodalia-gtk`, no libadwaita) to
[Nodalia UI](https://github.com/getnodalia/nodalia-ui), the framework of the Nodalia suite, one at
a time. Notes, Calculator, Calendar, Reminders, Weather and Screenshot are
on it already, and the new Store was written on it.

| App | Directory | Replaces |
| --- | --- | --- |
| System Monitor | `monitor/` | GNOME System Monitor |
| Settings | `ajustes/` | GNOME Control Center |
| Files (Archivador) | `archivador/` | Nautilus |
| Terminal | `terminal/` | Console, GNOME Terminal |
| Preview (Vista) | `vista/` | Sushi, Loupe, Papers, Showtime |
| Calculator | `calculadora/` | GNOME Calculator |
| Text Editor | `editor/` | GNOME Text Editor, gedit |
| Screenshot | `capturas/` | GNOME Screenshot |
| Calendar | `calendario/` | GNOME Calendar |
| Reminders | `recordatorios/` | GNOME Endeavour (To Do) |
| Notes | `notas/` | GNOME Notes |
| Weather | `tiempo/` | GNOME Weather |
| Maps | `mapas/` | GNOME Maps |
| Store (not packaged yet) | `tienda/` | the Bazaar-based Store |

`crates/nodalix-ui` is what the GTK apps share and `crates/nodalix-nui` what the Nodalia UI apps
share (window, theme, dialogs, portals, printing); `crates/nodalix-base` is the part both use, with
no interface in it (settings, translations, dates). `crates/nodalix-pim` (calendars and tasks in Evolution
Data Server) and `crates/nodalix-online` (online services) are shared by the apps that need them. One Cargo workspace (this directory) holds them all, so
there is one lock file and one revision of each Nodalia library: `nodalia-gtk`, `nodalia-theme` and
Nodalia UI are pinned to exact commits in `Cargo.toml`, and bumping one moves every app that uses
it together.

```sh
cd apps
cargo test --workspace            # needs GTK 4.20 or newer, and Rust 1.95
cargo clippy --workspace --all-targets -- -D warnings
cargo run -p nodalix-monitor
cargo run -p nodalix-settings
cargo run -p nodalix-archivador
cargo run -p nodalix-terminal   # also needs VTE
cargo run -p nodalix-calculator
cargo run -p nodalix-editor -- file.txt   # also needs GtkSourceView
cargo run -p nodalix-screenshot   # needs a desktop with the screenshot portal
cargo run -p nodalix-vista -- file.pdf   # also needs Poppler and GtkSourceView
cargo run -p nodalix-calendar    # needs Evolution Data Server
cargo run -p nodalix-reminders   # needs Evolution Data Server
cargo run -p nodalix-notes
cargo run -p nodalix-weather     # needs libsoup 3
cargo run -p nodalix-maps        # needs libsoup 3 and libshumate
cargo run -p nodalix-store-app   # needs NXPM on the session bus
```

Nodalix uses the system font (Adwaita Sans) and ships no other. `crates/nodalix-ui/src/base.css`
points NDL's font variables at it and converts NDL's px sizes to pt, which GTK scales with the
system's text size. Every colour comes from an NDL token; apps never name one.

Strings are English in the source with a Spanish table in each app's `i18n.rs`; a test fails for a
string without a translation.

All of them are packaged by `packaging/nodalix-native-apps/`, one package per app, and are part of
the release set (`release/components.json`), the session (`nodalix-gnome`) and the ISO. Settings,
System Monitor and Archivador take the place of their GNOME packages. Terminal, Vista, Calculator
and Text Editor replace Console, Papers, Loupe, Showtime, Sushi, GNOME Calculator and GNOME Text
Editor: new installs do not ship them, and an upgrade removes them once, at the first boot
(`nodalix-retire-replaced-apps`), keeping any that another package still needs. A person can
install them again. Vista (pictures, PDFs, video, audio) and
Text Editor (text and code) are the system's default for those types, in `/etc/xdg/mimeapps.list`;
what a person picks in Settings wins over it. Terminal is the default terminal, through
`xdg-terminals.list`, the keyboard's calculator key opens Calculator and Print opens Screenshot.
Calendar and Maps replace GNOME Calendar and GNOME Maps in the same way, and are the default for
`.ics` files and `geo:` links. Reminders and Notes are new. Weather is installed beside GNOME
Weather, which stays: GNOME Shell only shows the forecast in the clock menu when it is installed.

To try them as installed apps from a checkout: `tools/install-native-apps-local.sh`.
