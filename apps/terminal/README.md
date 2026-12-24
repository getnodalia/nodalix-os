# Terminal

The terminal emulator of Nodalix OS, built with Nodalia UI and the
[Nodalia Design Language](https://github.com/getnodalia/nodalia-design). The emulation (escape
sequences, the grid, history, the pseudoterminal) is that of
[Alacritty](https://github.com/alacritty/alacritty) (`alacritty_terminal`, Apache-2.0); the window
and every cell on screen are drawn here.

## What it does today

| Area | State |
| --- | --- |
| Tabs | A strip of tabs in the header (new tab with `+`, close with the tab's button or a middle click, the wheel moves the strip). A new tab opens in the folder of the current shell. Closing a tab, a split or the window asks first when a program other than the shell is running in the foreground, and Enter alone does not answer yes. |
| Colours | Every colour comes from the NDL tokens (`terminal-core/src/colors.rs`), so light, dark and the accent reach the terminal like the rest of the desktop: red, green, yellow and blue are the status colours, cyan is the accent, magenta is red and blue mixed, and "black" and "white" are the dark and the light end of the two surfaces. 256 colours and true colour. |
| Text | The system's monospace font, 6 to 48 pt in Preferences, Ctrl+plus / Ctrl+minus / Ctrl+0 to zoom a window, scrollback up to a million lines, block, beam or underline cursor, blinking or not. Line and block characters are drawn to the cell, so boxes close without gaps. Wide characters take two cells. Input methods write at the cursor. |
| Splits | A tab can hold several terminals: Ctrl+Shift+O splits to the right, Ctrl+Shift+E below (also in the menus). Ctrl+Shift+arrows (or Ctrl+Alt+arrows where the desktop does not take them) move between them, Ctrl+Shift+Return enlarges one and back, the divider is dragged with the mouse, and Ctrl+Shift+W closes the split that has the keyboard. F11 goes fullscreen. |
| Mouse | Drag to select, double click for a word, triple for a line, Alt for a block, middle click pastes the last selection. A program that asks for the mouse gets it; hold Shift to select anyway. |
| Links | Web addresses in the output and OSC 8 hyperlinks open with Ctrl+click (and from the right-click menu). Only `http`, `https`, `ftp` and `mailto` are opened: what a program prints is not trusted to name any other target. |
| Search | Ctrl+Shift+F, whatever the case, comes round at the ends; Enter and Shift+Enter, or F3 and Shift+F3 while searching, step through. |
| Clipboard | Ctrl+Shift+C and Ctrl+Shift+V, the right-click menu, and optionally copy on select. Ctrl+Insert and Shift+Insert, which Super+C and Super+V send, use the clipboard too. Ctrl+V pastes and Ctrl+C copies while something is selected; with no selection it is the interrupt. A program may set the clipboard (OSC 52) but not read it. |
| Command line | `-e cmd args…` or `-- cmd args…`, `--working-directory DIR` (`-w`), `--title T`, `--tab` to open a tab in the running window. Each window is its own process, so a busy one never stalls another. A program started with `-e` that fails keeps its tab, with the exit status, instead of vanishing. These are the options `xdg-terminal-exec` and "Open in terminal" entries use. |
| Preferences | Appearance (follow the system, light, dark), font size, cursor, scrollback, copy on select, in `~/.config/nodalix/terminal.json`. A file that does not parse, or a value out of range, gives the default and never keeps the app from opening. |

Not done yet: profiles, a drop-down mode, a custom font picker, jumping between prompts, images in
the terminal, and screen readers do not get the text of the screen.

## Layout

| Crate | What it is |
| --- | --- |
| `crates/terminal-core` | What is not drawing: command line, settings, shell choice and environment, the session over Alacritty's emulation, what keys and the mouse send, colours, line characters, links, the split tree. No interface; unit tested, sessions against real shells. |
| `crates/terminal` | The window: tabs and splits (`app.rs`, `app/draw.rs`), the grid on screen (`view.rs`). Driven in tests without a display. |

```sh
cd apps
cargo test -p terminal-core -p nodalix-terminal
cargo run -p nodalix-terminal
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
