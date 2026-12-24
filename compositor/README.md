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

To open a program in it from the start:

```sh
cargo run --release -- --spawn foot
```

Apps that only run once per session (most Nodalix apps) reopen on the outer
desktop. Give the engine its own session bus to avoid that:

```sh
dbus-run-session -- cargo run --release
```

It needs Rust 1.95 or newer and the development files of Wayland, xkbcommon and
EGL (on Arch and CachyOS: `wayland`, `libxkbcommon` and `mesa`).

## Keys

Inside a window the shortcuts use **Alt**, because the outer desktop keeps the
Super key for itself.

| Keys | Action |
|------|--------|
| Alt+Return | Open a terminal (`NODALIX_TERMINAL` chooses which) |
| Alt+Left, Alt+Right | Tile to half of the screen |
| Alt+Up, Alt+Down | Maximise, restore |
| Alt+F | Full screen |
| Alt+Tab | Next window |
| Alt+Q or Alt+F4 | Close the window |
| Alt+Shift+E | Quit the engine |
| Alt+drag, Alt+right drag | Move, resize |

## What works

Windows (open, move, resize, tile, maximise, full screen, close), popups,
keyboard with your layout, pointer, clipboard and primary selection, drag and
drop, and the layer-shell protocol that the bar and the dock will use.

## What is missing

Running as a real session (screen, input devices, several monitors, scaling,
XWayland), workspaces, the overview, animations, blur, the bar, the dock, the
launcher, notifications and the lock screen.

## Check it

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```
