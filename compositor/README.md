# Nodalix compositor

Nodalix's own window engine, written in Rust on top of Smithay. It is an early
prototype: it runs inside a window of the desktop you already use, takes the
screens from a text console, or, installed by hand, is one more session of the
login screen. It does not replace the current session.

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

The bar shows the "Aplicaciones" button, the workspaces, the menus of the window
in use, the date and time (which opens the clock's menu)
and the button of quick settings. That button shows how the computer stands: the
network (the Wi-Fi's strength, a cable or none), Bluetooth when something is
connected, the sound or that it is silenced, "do not disturb", and the battery
with its number. A dot beside the time says that a notification has come since
the clock's menu was last opened. A sign with nothing to tell is left out.

The application view (`nodalix-launcher`) opens with that button or with the
keys below. Type to search, move with the arrows, open with Return and leave
with Escape. It lists what is installed, with the icons of your icon theme. The
engine looks for it next to its own program; `NODALIX_LAUNCHER` points elsewhere.
Build the whole workspace (`cargo build --release`) so both are there.

It also answers sums ("129,90*3+10"), with the calculator app's own arithmetic:
Return copies the result. Whatever is typed can be searched on the web, with
Return when no application is called that, or with Ctrl+Return.

Apps that only run once per session (most Nodalix apps) reopen on the outer
desktop. Give the engine its own session bus to avoid that:

```sh
dbus-run-session -- ./target/release/nodalix-compositor --spawn ./target/release/nodalix-panel
```

It needs Rust 1.95 or newer and the development files of Wayland, xkbcommon,
EGL, GBM, libinput, libseat, udev and PAM (on Arch and CachyOS: `wayland`,
`libxkbcommon`, `mesa`, `libinput`, `seatd`, `systemd-libs` and `pam`).

## On the real screens

This is new and has only run in a virtual machine. Change to a text console
(Ctrl+Alt+F3), log in, and build as above. Then, the first times, give it an end
with `timeout`, so a problem cannot leave the screens taken:

```sh
dbus-run-session -- timeout 120 ./target/release/nodalix-compositor --session
```

It starts the bar by itself. Super+Shift+E leaves, and Ctrl+Alt+F1 or F2 goes
back to your desktop and leaves the engine running.

Screens look as GNOME's settings left them (`~/.config/monitors.xml`):
resolution, refresh, size, place, rotation and which are turned off, for each
set of screens plugged in. With
nothing kept each gets its own resolution at its fastest refresh, dense ones are
enlarged and they go left to right. `NODALIX_SCALE` sets the size by hand (`1.25`),
`NODALIX_DRM_DEVICE` chooses the graphics card
(`/dev/dri/card1`) and `NODALIX_NO_CURSOR_PLANE=1` draws the pointer into the
picture, for hardware that shows it wrongly. Only the screens wired to one
graphics card are used.

The mouse and the touchpad are set up as chosen in Settings, and follow a change
at once: speed, natural scrolling, left-handed, mouse acceleration, tap to
click, how to scroll and to press the second button, and ignoring the touchpad
while typing.

On a touchpad, three fingers (or four) up show the overview, and up again the
application view; down goes back; sideways changes workspace. Pinches and two
fingers go to the program, so that maps and pictures zoom.

## As a session of the login screen

This has not been tried on a real computer yet. It adds a session beside the
ones there are; GNOME stays as it is.

```sh
cd compositor
cargo build --release
sudo ./install.sh
```

Log out and choose «Nodalix (shell propia, en pruebas)» at the login screen.
Ctrl+Alt+F3 reaches a text console if the screens get stuck, and
`journalctl --user -b` has what the engine said. `sudo ./install.sh --remove`
takes it all away. For sharing the screen install `xdg-desktop-portal-wlr`, and
for X11 programs `xwayland-satellite`.

At a login the engine hands its socket to the user's systemd and D-Bus, and
starts `graphical-session.target` with the programs set to open at the start.

## X11 programs

Games and older applications that only speak X11 open through
[xwayland-satellite](https://github.com/Supreeeme/xwayland-satellite) (on Arch
and CachyOS: `sudo pacman -S xwayland-satellite`). It starts when the first one
asks for the display, so it uses nothing until then, and without it everything
else works the same. `NODALIX_XWAYLAND` names another copy of the program. Their
title bars are drawn by it, not yet in Nodalia Design.

## The menu bar

The first menu carries the application's name and works for every window: new
window, full screen, close, and leave the application. After it come the
program's own menus, when it has them on the bus: GTK programs tell the engine
where they are (`gtk_shell1`), and they are read by `global-menu`, the reader the
GNOME session of Nodalix already installs. While it is there, GTK programs hide
their own menu bar; without it they keep it and the bar shows only the first
menu. Point at another title to change menus, walk them with the arrows, and a
menu longer than the screen scrolls. Other shells see none of this: the engine's
side is a protocol of its own (`protocols/nodalix-app-menu-v1.xml`).

Tried with GTK 3 and GTK 4 programs in a window. Not tried with Qt or Electron
programs. X11 programs are behind the X11 bridge, so theirs are found only when
the reader can tell them by name.

## Dock

`nodalix-dock` shows the pinned applications (the desktop's favourites, so those
from GNOME Shell carry over), the other open ones after a line, and the button of
the application view. A click starts an application or brings it forward, and
walks its windows when it is already in front; the middle button opens another
window; the right button offers to pin or unpin it. Carry an icon along the dock
to put it somewhere else: the others make room, and an open application carried
among the pinned ones is pinned there. The engine slides it away
while the window in use needs its place; push the pointer against the bottom
edge to call it back. Every screen has its own bar and dock, each gives way on
its own, and the application view and the cards open on the screen the pointer
is on. On the real screens it starts with the engine; inside a
window add `--spawn ./target/release/nodalix-dock`.

## Notifications

`nodalix-notifications` answers to `org.freedesktop.Notifications` and shows up
to three banners under the middle of the bar, with their icon or picture, their
buttons and a cross. A banner leaves by itself unless it is urgent or the pointer
is on it, and the desktop's "do not disturb" switch silences all but the urgent
ones. It starts with the engine on the real screens. Inside a desktop that
already shows notifications it needs its own session bus.

## Quick settings

The button at the right of the bar, the one with the speaker, opens
`nodalix-quick`: volume (PipeWire, `wpctl`), the screen's light (logind), Wi-Fi
(NetworkManager), Bluetooth, dark mode, "do not disturb", the power profile,
the settings app, and suspend, restart, power off and log out. What a machine
does not have is not shown. Restarting and powering off take a second press,
also inside a window, where they act on the real computer. Logging out is only
offered when the engine is the session.

The arrows open the lists. Next to the volume, where the sound goes and comes
from. On Wi-Fi, the networks in reach: one that needs nothing is joined with a
press, a new one asks for its password, which goes straight to NetworkManager
and nowhere else, and company networks are left to the settings app. On
Bluetooth, the paired devices, pressed to connect or let go; pairing a new one
is done in the settings app.

## The permission window

When a program needs permission for something of the system's, `nodalix-polkit`
dims the desktop and asks for your password. The password is checked by polkit's
own helper, which is the only thing that can grant anything; it never passes
through the part that waits for requests, and the keys are taken before the
toolkit that draws the window can keep copies of them. A wrong password can be
tried three times. Only the shell can draw over
everything, so no other program can put up a window that passes for it.

## The clock's menu

The date in the middle of the bar opens `nodalix-clock`: the past notifications
on one side, the month on the other. A press on a notification does what a press
on its banner would have done, the cross takes it away and "Borrar" takes them
all. `nodalix-notifications` keeps the last fifty while the session lasts;
nothing is written to disk. One that its program marks as passing is not kept.

## Media keys

The keys of volume, microphone, screen light and playback are taken by the
engine, which starts `nodalix-osd` with what was asked. It turns the sound with
`wpctl`, the light through logind and the player over MPRIS, and shows a pill
with the new level for a moment. Holding volume or light goes on stepping.

## The lock screen

Super+L (Alt+L in a window), or "Bloquear" among the ways to stop, locks the
screen with `nodalix-lock`, which speaks ext-session-lock. While locked the
engine draws and listens to nothing else; only changing console and the media
keys still work. If the lock's program dies the screen stays locked and the
engine starts another, up to three times, after which Super+L starts it again.
The password is checked by PAM with the rules of `data/nodalix-lock.pam`, to be
installed as `/etc/pam.d/nodalix-lock`, and with those of logging in where they
are not. "Suspender" locks first.

`nodalix-idle`, which draws nothing, looks after an unattended computer. After
the time of `org.gnome.desktop.session idle-delay` with nobody there (0 is
never) the screens go dark, and lock unless
`org.gnome.desktop.screensaver lock-enabled` is off; any key or movement lights
them again. It also locks before the computer sleeps, closing the lid included,
and on `loginctl lock-session`. A window on screen that asks not to be taken as
unused, as a video or a game does, keeps the screens lit. Screens are only
turned off where the engine is the session.

## Screenshots

Print (or Super+Shift+4, or Super+Shift+S) freezes the screens: drag to keep an
area, click to keep the whole screen under the pointer, Esc to leave. Shift+Print
(or Super+Shift+3) keeps every screen whole, and Alt+Print the window in use, with
its see-through corners. `nodalix-capture` saves the picture in the Screenshots
folder of your pictures under the name the Screenshot app uses, puts it in the
clipboard and shows a banner that opens it. A small process of its own holds the
clipboard until something else is copied.

The pictures come from the engine through `ext-image-copy-capture`, offered only
to the shell and to `xdg-desktop-portal-wlr`.

Other programs ask through the desktop portals. `nodalix-capture --portal` answers
the screenshot portal, and screens and windows are shared by
`xdg-desktop-portal-wlr`, which asks what to share with `nodalix-capture --choose`.
The files that tie this together are in `data/portal/`: `nodalix.portal` goes to
`/usr/share/xdg-desktop-portal/portals/`, `nodalix-portals.conf` to
`/usr/share/xdg-desktop-portal/`, the `.service` file to
`/usr/share/dbus-1/services/` and `xdg-desktop-portal-wlr.conf` to
`/etc/xdg/xdg-desktop-portal-wlr/Nodalix`.

## Switching windows

Alt+Tab (and Super+Tab) shows every window of every workspace small and named,
the last used first; a quick tap goes straight to the previous one. The arrows
and the pointer also move the mark.

## Overview

The Super key alone, or Super+W, shows the windows of the workspace side by side
and every workspace above them. Click a window to go to it, a workspace to show
it, or empty room to leave. Drag a window onto a workspace to send it there.
The arrows, Return, Delete (close), Page Up, Page Down, Escape and the mouse
wheel work too. Inside a window of another desktop only Alt+W opens it.

With `org.gnome.desktop.interface enable-hot-corners` on (Settings), pushing the
pointer into a screen's top left corner opens and closes it too.

## Wallpaper and blur

The engine draws the desktop's wallpaper (JPEG, PNG or WebP;
`NODALIX_WALLPAPER` names another file) and makes a blurred copy of it once, off
the main thread. The bar, the application view and the overview sit on that
copy, so the blur costs nothing while you work. Windows are not blurred, and
animated wallpapers do not play yet.

## Snapping and automatic tiling

Drag a window to a side of the screen for half of it, to the top to maximise, or
towards an end of a side for a quarter. A tinted frame shows where it will go.

Automatic tiling is Nodalix's mosaic: up to four windows share the screen, the
rest float. Super+T turns it on and off, and it starts on if the desktop already
had it on (`NODALIX_TILING=1` or `0` decides by hand). Drag a window to move it
in the mosaic, resize one and its neighbours follow, and Super+Shift+Space takes
the window in use out of it. Dialogs and windows of a fixed size stay floating.

## Animations

A window that opens grows into place and one that closes shrinks and fades.
Maximising, restoring, snapping to an edge and arranging the mosaic take a
window from where it was to where it goes. A change of workspace slides and the
application view fades in. All of it with the times and curves of Nodalia Design.
They follow the desktop's "reduce animations" setting, and
`NODALIX_ANIMATIONS=0` turns them off.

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
| Alt+T | Automatic tiling on or off |
| Alt+Shift+Space | The window in use out of the mosaic, or back in |
| Alt+Up, Alt+Down | Maximise, restore |
| Alt+F | Full screen |
| Alt+Tab, Alt+Shift+Tab | The window switcher: let go of Alt to choose, Esc to cancel, Q closes the marked one |
| Print, Alt+Shift+4 or Alt+Shift+S | Screenshot of what you mark |
| Shift+Print or Alt+Shift+3 | Screenshot of the screens |
| Alt+Print | Screenshot of the window in use |
| Alt+Page Up, Alt+Page Down | Previous, next workspace |
| Alt+Shift+Page Up, Alt+Shift+Page Down | Take the window there |
| Alt+Q or Alt+F4 | Close the window |
| Alt+Shift+E | Quit the engine |
| Alt+drag, Alt+right drag | Move, resize |

## What works

Windows (open, move, resize, tile, maximise, full screen, close), popups,
keyboard with your layout, pointer, clipboard and primary selection, drag and
drop, snapping by dragging, automatic tiling, the overview, workspaces (as many as are in use plus an empty one), and the layer-shell
protocol that the bar and the dock use. On the real screens also several of
them, plugging and unplugging, changing console, and the mouse and touchpad as
set in Settings, with gestures. Gestures and device settings have not been tried
on a real touchpad. X11 programs
when xwayland-satellite is installed. Programs can hold the mouse, as games do.

## What is missing

A second graphics card, settings of its own for the screens,
suspend, the keys of the keyboard's light, animated wallpapers, blur behind
menus and the events of the calendar. The dock does not shrink
when it has many applications.

## What only the shell may do

Drawing over everything, seeing the list of open windows and of workspaces,
taking pictures of the screens, reading the clipboard with no window and
locking the session are offered only to Nodalix's own programs: the engine looks
at which file each program that connects is running. Anything else is not told
that those exist. To use another bar or launcher, start the engine with
`NODALIX_OPEN_SHELL=1`, which lets every program in.

## Check it

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```
