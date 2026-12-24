# Nodalix compositor

Nodalix's own window engine, written in Rust on top of Smithay. It is an early
prototype: it runs inside a window of the desktop you already use, so it can be
tried without logging out. It does not replace the current session and nothing
installs it.

The design and the phases up to 0.8.0 are in the project's design document.

## Run it

```sh
cd compositor
cargo run --release
```

To start it with its top bar and a program already open:

```sh
cargo build --release
./target/release/nodalix-compositor --spawn ./target/release/nodalix-panel --spawn foot
```

The bar shows the "Aplicaciones" button, the workspaces, the open windows, which
you can click to bring forward, and the date and time.

The application view (`nodalix-launcher`) opens with that button or with the
keys below. Type to search, move with the arrows, open with Return and leave
with Escape. It lists what is installed, with the icons of your icon theme. The
engine looks for it next to its own program; `NODALIX_LAUNCHER` points elsewhere.
Build the whole workspace (`cargo build --release`) so both are there.

Apps that only run once per session (most Nodalix apps) reopen on the outer
desktop. Give the engine its own session bus to avoid that:

```sh
dbus-run-session -- ./target/release/nodalix-compositor --spawn ./target/release/nodalix-panel
```

It needs Rust 1.95 or newer and the development files of Wayland, xkbcommon and
EGL (on Arch and CachyOS: `wayland`, `libxkbcommon` and `mesa`).

## Keys

Inside a window the shortcuts use **Alt**, because the outer desktop keeps the
Super key for itself.

| Keys | Action |
|------|--------|
| Alt+Space | Open or close the application view |
| Alt+Return | Open a terminal (`NODALIX_TERMINAL` chooses which) |
| Alt+Left, Alt+Right | Tile to half of the screen |
| Alt+Up, Alt+Down | Maximise, restore |
| Alt+F | Full screen |
| Alt+Tab | Next window |
| Alt+Page Up, Alt+Page Down | Previous, next workspace |
| Alt+Shift+Page Up, Alt+Shift+Page Down | Take the window there |
| Alt+Q or Alt+F4 | Close the window |
| Alt+Shift+E | Quit the engine |
| Alt+drag, Alt+right drag | Move, resize |

## What works

Windows (open, move, resize, tile, maximise, full screen, close), popups,
keyboard with your layout, pointer, clipboard and primary selection, drag and
drop, workspaces (as many as are in use plus an empty one), and the layer-shell
protocol that the bar and the dock use.

## What is missing

Running as a real session (screen, input devices, several monitors, scaling,
XWayland), the overview, animations, blur, the rest of the bar
(menu and quick settings), the dock, notifications and the lock screen. Any program inside can read the list of open windows; that has to be
limited to the shell before this becomes a session.

## Check it

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```
