# Terminal

The terminal emulator of Nodalix OS, written in Rust on GTK 4 and VTE with the
[Nodalia Design Language](https://github.com/getnodalia/nodalia-design) (`nodalia-gtk`, no
libadwaita). The terminal itself is VTE, the engine every GTK terminal uses; what is Nodalix's is
the window around it and the way it is coloured.

## What it does today

| Area | State |
| --- | --- |
| Tabs | A strip of tabs in the header (new tab with `+`, close with the tab's button or a middle click, scroll over the strip to move it). A new tab opens in the folder the current shell reports through OSC 7. Closing a tab or the window asks first when a program other than the shell is running in the foreground. |
| Colours | Every colour is an NDL token, read from hidden labels (`colors.rs`), so light, dark, high contrast and the accent reach the terminal like any other widget: background and text are the window's, red, green, yellow and blue are the status colours, cyan is the accent, magenta is red and blue mixed, and "black" and "white" are the dark and the light end of the two surfaces, so they keep their meaning in both modes. The cursor is the accent. |
| Text | Monospace at the size chosen in Preferences (6 to 48 pt), Ctrl+plus / Ctrl+minus / Ctrl+0 to zoom a window, scrollback up to a million lines, block, beam or underline cursor, blinking or not. |
| Splits | A tab can hold several terminals: Ctrl+Shift+O splits to the right, Ctrl+Shift+E below (also in the menus). Ctrl+Shift+arrows (or Ctrl+Alt+arrows where the desktop does not take them) move between them, Ctrl+Shift+Return enlarges one and back, the divider is dragged with the mouse, and Ctrl+Shift+W closes the split that has the keyboard. F11 goes fullscreen. |
| Links | Web addresses in the output and OSC 8 hyperlinks open with Ctrl+click (and from the right-click menu). Only `http`, `https`, `ftp` and `mailto` are opened: what a program prints is not trusted to name any other target. |
| Search | Ctrl+Shift+F, case-insensitive, wraps around, F3 / Shift+F3 for next and previous. |
| Clipboard | Ctrl+Shift+C and Ctrl+Shift+V, the right-click menu, and optionally copy on select. Ctrl+Insert and Shift+Insert, which Super+C and Super+V send, use the clipboard too. Ctrl+V pastes and Ctrl+C copies while something is selected; with no selection it is the interrupt. |
| Command line | `-e cmd args…` or `-- cmd args…`, `--working-directory DIR` (`-w`), `--title T`, `--tab` to open a tab in the running window. One process serves every window. A program started with `-e` that fails keeps its tab, with the exit status, instead of vanishing. These are the options `xdg-terminal-exec` and "Open in terminal" entries use. |
| Preferences | Appearance (follow the system, light, dark), font size, cursor, scrollback, copy on select, in `~/.config/nodalix/terminal.json`. A file that does not parse, or a value out of range, gives the default and never keeps the app from opening. |

Not done yet: profiles, a drop-down mode, a custom font picker, jumping between prompts.

## Layout

| Crate | What it is |
| --- | --- |
| `crates/terminal-core` | What is not drawing: command line, settings, shell choice and child environment, OSC 7 folder, zoom steps, clipboard keys, which split is next to which. No GTK; unit tested. |
| `crates/terminal` | The GTK application: window, tabs and splits (`window.rs`, `tab.rs`, `pane.rs`), colours, preferences. |

```sh
cd apps
cargo test -p terminal-core            # no GTK needed
cargo run -p nodalix-terminal          # needs GTK 4.20 and VTE (vte4 on Arch)
cargo run -p nodalix-terminal -- -e htop
```

Strings are English in the source with a Spanish table in `i18n.rs`; a test fails for a `tr("…")`
without a translation.

## The default terminal

Terminal is packaged as `nodalix-terminal` and is what `xdg-terminal-exec` starts (Super+Return and
programs that need a terminal). The package lists it in
`/usr/share/xdg-terminal-exec/gnome-xdg-terminals.list`, and the login migration lists it in
`~/.config/xdg-terminals.list` for new accounts and for those that still had the Ghostty line
Nodalix used to write. A list a person wrote is left as it is.

Up to 0.7 Nodalix shipped Ghostty. 0.8 no longer installs it, and on upgrade removes it once, at
the next boot, when this app is installed; installing it again keeps it.
