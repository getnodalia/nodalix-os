# Nodalix compositor

Nodalix's own window engine, written in Rust on top of Smithay. It is an early
prototype: it runs inside a window of the desktop you already use, or takes the
screens from a text console. It does not replace the current session and nothing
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

It needs Rust 1.95 or newer and the development files of Wayland, xkbcommon,
EGL, GBM, libinput, libseat and udev (on Arch and CachyOS: `wayland`,
`libxkbcommon`, `mesa`, `libinput`, `seatd` and `systemd-libs`).

## On the real screens

This is new and has only run in a virtual machine. Change to a text console
(Ctrl+Alt+F3), log in, and build as above. Then, the first times, give it an end
with `timeout`, so a problem cannot leave the screens taken:

```sh
dbus-run-session -- timeout 120 ./target/release/nodalix-compositor --session
```

It starts the bar by itself. Super+Shift+E leaves, and Ctrl+Alt+F1 or F2 goes
back to your desktop and leaves the engine running.

Screens are laid out left to right and dense ones are enlarged. `NODALIX_SCALE`
sets the size by hand (`1.25`), `NODALIX_DRM_DEVICE` chooses the graphics card
(`/dev/dri/card1`) and `NODALIX_NO_CURSOR_PLANE=1` draws the pointer into the
picture, for hardware that shows it wrongly. Only the screens wired to one
graphics card are used.

## X11 programs

Games and older applications that only speak X11 open through
[xwayland-satellite](https://github.com/Supreeeme/xwayland-satellite) (on Arch
and CachyOS: `sudo pacman -S xwayland-satellite`). It starts when the first one
asks for the display, so it uses nothing until then, and without it everything
else works the same. `NODALIX_XWAYLAND` names another copy of the program. Their
title bars are drawn by it, not yet in Nodalia Design.

## Overview

The Super key alone, or Super+W, shows the windows of the workspace side by side
and every workspace above them. Click a window to go to it, a workspace to show
it, or empty room to leave. The arrows, Return, Delete (close), Page Up, Page
Down, Escape and the mouse wheel work too. Inside a window of another desktop
only Alt+W opens it.

## Animations

A window that opens grows into place, a change of workspace slides and the
application view fades in, with the times and curves of Nodalia Design. They
follow the desktop's "reduce animations" setting, and `NODALIX_ANIMATIONS=0`
turns them off.

## Keys

On the real screens the shortcuts use **Super**. Inside a window they use
**Alt**, because the outer desktop keeps the Super key for itself; the table
shows that case.

| Keys | Action |
|------|--------|
| Alt+Space | Open or close the application view |
| Alt+W, or Super alone on the real screens | Open or close the overview |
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
drop, the overview, workspaces (as many as are in use plus an empty one), and the layer-shell
protocol that the bar and the dock use. On the real screens also several of
them, plugging and unplugging, changing console and tap to click. X11 programs
when xwayland-satellite is installed. Programs can hold the mouse, as games do.

## What is missing

A second graphics card, settings for the screens (place, size, refresh rate),
suspend, brightness and volume keys, moving windows between workspaces by
dragging them in the overview, animations for closing, maximising and tiling, blur, the rest of the bar (menu and quick settings), the
dock, notifications and the lock screen.
Any program inside can read the list of open windows; that has to be limited to
the shell before this becomes a session.

## Check it

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```
