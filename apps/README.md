# Native Nodalix apps

Apps written for Nodalix OS in Rust with the
[Nodalia Design Language](https://github.com/getnodalia/nodalia-design), so that every core app
looks and behaves the same. All of them are built with
[NodUI](https://github.com/getnodalia/nodui), the framework of the Nodalia suite.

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
| Store | `tienda/` | the Bazaar-based Store |

`crates/nodalix-nui` is what the apps share (window, theme, dialogs, portals, printing);
`crates/nodalix-base` is the part with no interface in it (settings, translations, dates). `crates/nodalix-pim` (calendars and tasks in Evolution
Data Server) and `crates/nodalix-online` (online services) are shared by the apps that need them. One Cargo workspace (this directory) holds them all, so
there is one lock file and one revision of each Nodalia library: `nodalia-theme` and
Nodalia UI are pinned to exact commits in `Cargo.toml`, and bumping one moves every app that uses
it together.

```sh
cd apps
cargo test --workspace            # needs Rust 1.95 or newer
cargo clippy --workspace --all-targets -- -D warnings
cargo run -p nodalix-monitor
cargo run -p nodalix-settings
cargo run -p nodalix-archivador
cargo run -p nodalix-terminal
cargo run -p nodalix-calculator
cargo run -p nodalix-editor -- file.txt
cargo run -p nodalix-screenshot   # needs a desktop with the screenshot portal
cargo run -p nodalix-vista -- file.pdf   # also needs Poppler, GdkPixbuf and GStreamer
cargo run -p nodalix-calendar    # needs Evolution Data Server
cargo run -p nodalix-reminders   # needs Evolution Data Server
cargo run -p nodalix-notes
cargo run -p nodalix-weather     # needs libsoup 3
cargo run -p nodalix-maps        # needs libsoup 3
cargo run -p nodalix-store-app   # needs NXPM on the session bus
```

The system font is Nodalia Arco (`packaging/nodalix-fonts`), with Arco Mono for Terminal and
code and Adwaita Sans and Mono as fallbacks. When installed, Nodalia Emoji is the next
face after the text family. NodUI can otherwise discover a monochrome last-resort face before
its generic emoji query. A shared file mapping keeps the colour font outside the binaries. `crates/nodalix-nui/src/theme.rs` follows the system text size. Every
colour comes from an NDL token; apps never name one.

The top bar reads each native app's GMenu and GActionGroup from the session bus at
`os.nodalix.Menu.p<PID>`, object path `/os/nodalix/Menu`. Nodalia UI supplies View and Window
commands. Settings mirrors its sidebar and search, including the mouse and display pages.
The editor also offers File and Editing commands for its active window and disables
them while a dialog or file operation is pending. To add commands, implement `Screen::app_menu`
and `Screen::menu_action` with the app's existing command handlers. Use `Screen::app_menu_enabled`
to protect modal states. The installer and dedicated setup windows never export menus.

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
`.ics` files and `geo:` links. Reminders and Notes are new. On new installations the clock menu uses Nodalix Weather
directly. The clock reads the selected place, unit and time zone with the same code as the app.
A previous GNOME Weather installation and its saved locations survive upgrades.

To try them as installed apps from a checkout: `tools/install-native-apps-local.sh`.
