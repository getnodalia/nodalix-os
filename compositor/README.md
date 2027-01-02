# Nodalix compositor

Nodalix's window engine is written in Rust on top of Smithay. It can run nested,
take the displays from a console or run as a separate Wayland login. The 0.8.0
candidate boots this session on the live ISO. The graphical installer and
the shell run as the live user. The compatibility session remains available
for recovery and is exercised in a second VM. See [ISO setup](../docs/iso.md).

## Updating an existing Nodalix installation

Since 0.8.0-beta.2, the signed release manifest requires `nodalix-session`.
The updater installs its twelve native binaries, menu helper, session entry, schemas, portals and
PAM configuration together. Choose **Nodalix (Wayland Preview)** in GDM
to run the new desktop. The existing **Nodalix** session remains available.
See the [upgrade instructions](../docs/release-notes/v0.8.0-beta.4.md).

## Standalone session package for Arch test machines

Run `bash tools/build-nodalix-session.sh` from a committed checkout as an
unprivileged Arch builder with the build and runtime dependencies installed.
The source archive, checked recipe and package go to `dist/native-session/<revision>/`.
Use `--prepare-only` to prepare just the first two. Both paths use HEAD, including
the recipe, so uncommitted changes are excluded. This does not install a package.

The optional `nodalix-session-preview` package registers a separate
**Nodalix (Wayland Preview)** entry. Its executable is the compositor, next to all
eleven trusted clients. It stages the lock's PAM file, D-Bus service and portals
for the Nodalix desktop. It reuses the distro's desktop GSettings data for fonts,
cursor, icons and background. There is no GNOME Shell or Mutter launch step.
The existing login entry is untouched. Check the separate entry first in a test
VM with a working recovery session. Test login, locking and unlocking, polkit,
screen sharing, suspend, output changes and logout before switching defaults.

The design and the phases up to 0.8.0 are in the project's design document.

## Try the whole desktop inside a window

From the repository root on Linux, `bash tools/preview-nodalix.sh` builds the
pinned workspace and starts the engine, bar, dock and notifications on a
private session bus. It never requests the real seat or starts a policy agent.
Alt+Space opens Spotlight. The grid button on the dock opens the application view. Alt+Shift+E leaves the nested desktop.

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

The bar shows Buscar, the workspaces, the active application and its global
menus. Use the overview, dock or window search to switch windows. On narrow
screens a single overflow button keeps complete menus away from the clock.
Apps without an exported menu show only the application name.

The compositor supplies foreground credentials over the panel's private
socket. The panel helper reads GMenu and GAction from NodUI apps on the
session bus and accepts com.canonical.dbusmenu registrations that match the
active process unambiguously. The panel drops previous actions when focus
changes. It never uses window titles to look up an action. X11 clients routed
through a shared satellite cannot be identified individually by that PID.

The date and time open the clock menu. Quick settings shows the
network (the Wi-Fi's strength, a cable or none), Bluetooth when something is
connected, the sound or that it is silenced, "do not disturb", and the battery
with its number. The bell opens notification history. Its dot marks news since
the clock menu was last opened. On small screens the dot moves beside the time.

Select the audio indicator to show supported MPRIS controls inline. The source
counter or a secondary click switches players. A game or call that only exposes
a playback stream opens the mixer directly. A secondary click on the speaker
opens the same mixer. The panel queries MPRIS on a worker and
uses the unique session bus owner for commands. Pulse stream changes use the
existing audio subscription, with a 30-second fallback scan.

The desktop is the panel's separate `--widgets` mode on the bottom layer.
It takes no keyboard focus or exclusive zone. The sliders beside the date edit
the widgets. Switches add or remove a card, arrows move it up, and the minus
button folds the group. The layout is saved in `$XDG_CONFIG_HOME/nodalix/widgets`
(default `~/.config/nodalix/widgets`) and shared by the displays. The week opens
Calendar. Focus uses a monotonic deadline and notifies once at the end of the
session, even when folded. The two-minute CPU and memory histories open Monitor.
Sampling pauses while the group is folded or the performance widget is disabled.

Choose **•••** beside Hoy, Trabajo and Juego to assign a mode to the current
workspace. Create a mode such as Estudio from one of the three presets, select
**Dock propio para este modo** if desired and press **Guardar**. Configure the
widgets and pin, unpin or reorder applications as usual. On first use a private
dock copies the shared list. Returning to the shared dock leaves the private
list intact. Open applications can still appear as running. Workspaces that
select the same mode intentionally share its settings.

The panel follows ext-workspace-v1, recording the mode by workspace position.
The desktop keeps the original widgets file for the three presets and separate
widgets-<id> files for custom modes. The spaces.json file stores names, template
choices, assignments and lock preferences. Names are never used as paths.
The editor also offers local and UTC clocks, battery status, network byte
counters excluding loopback, and progress through the day and year.

Hoy, Trabajo and Juego each remember their cards, order, positions and sizes.
Drag any card, including the date, to move it. Release it near an edge to
align it. Overlapping drops use the nearest open space. Positions are relative
to the available area on each output. Changing resolution preserves the
original layout. Drag either lower corner to resize a widget. The date bar
keeps its controls at a fixed size. Neighbours move as you drag. Release to save the new size.
When a page is full, an impossible resize leaves the previous layout intact.
Select Perfil → Restablecer tamaño y posición for automatic columns.
Expanding the week reveals a full month. Larger cards show hourly weather
icons, taller performance graphs, focus progress and up to six files or projects.
Only the header and visible cards receive input and wallpaper blur.

Click the energy and bell indicators below the date to configure the current
profile. Trabajo defaults to balanced on mains and power saver on battery.
Juego requests performance on supported hardware while plugged in and balanced
on battery. At or below 20% on battery, managed modes use power saver. Both
profiles keep critical alerts and suppress other banners. The history remains
available. Choose Sistema to restore the prior value for either setting.
This is the default in Hoy. Changing the setting directly in Quick Settings
takes precedence until a profile is selected again.

The controls use powerprofilesctl and the existing show-banners preference.
A single worker serializes requests, reads the actual state back and keeps
a private recovery record next to the layout in `widget-overrides`. The first
read on a new installation leaves both settings unchanged.

Use the sliders, then Apps to pin any installed launcher.
Its widget uses the current desktop file. Up to eight declared quick actions
are available in pairs. Click the page number to move to the next pair.
Ábaco adds a local calculator. Vinilo, Spotify and VLC each show their own
MPRIS controls. Commands are checked against the service, owner and current
capabilities. The widget never starts another player to service a command.
Pluma, Lienzo, Lámina, Forja, Torno, Vortia, Trama, Ánima, Código, Celdas,
Letra and Papel filter the latest 32 visible documents by extension.
Select a filename to open it in that app, or its folder icon to reveal it
in Archivador. The header opens the app. Abrir uses Archivador’s filtered
file chooser. The extra folder button opens a workspace in a code editor or
a case with a system/controlDict file in Vortia.

Nuevo asks for a filename and creates a private blank document without
overwriting an existing path. Torno, Ánima and Trama start in their design
formats. Pluma uses SVG, Lienzo a transparent 1920 × 1080 PNG, Forja a DXF,
Código a Markdown file, Papel an A4 PDF, and the office apps DOCX, XLSX and
PPTX. Nuevo caso opens Vortia’s own wizard. Template generation is a
development tool. The installed shell embeds the blank files.

Specialised widgets are also available for Blender, FreeCAD, Inkscape, Krita,
GIMP, Audacity, Kdenlive, VS Code, VSCodium, Zed and the three LibreOffice
editors. A widget offers creation only when a compatible starter is available.
Paths stay separate from launch arguments, including file and URI slots in
Flatpak launchers. The shell checks the launcher again after the chooser closes.
The shell respects the session file history preference and never records
paths, commands, calculations or track titles in the widget configuration.
The profile shelf suggests up to eight apps in two rows when expanded. On smaller displays, page arrows and wheel or
trackpad scrolling keep entire cards together. Each monitor has its own page.

Tiempo uses the same city, units and cached forecast as the clock. Recientes
respects the session's file history setting and reveals a document in Archivador.
The Git card reads local checkout heads in common source folders such as
`~/Proyectos`, `~/Projects` and `~/Code`. Select a project to open the folder,
or the terminal icon to start a shell there. The GPU history uses DRM counters
or the NVIDIA driver utility when available. Missing metrics stay blank.
The desktop shares provider workers between outputs. Folding the group or
removing a card stops new requests for it.

Each card and the dock use cached gradients and a soft shadow. Set `NODALIX_BLUR=0` for opaque surfaces.

Panel sources share a bounded wakeup. A sink volume event reads only the
volume. Changes to "do not disturb" and notifications have separate signals.
The panel asks the current Nodalix notification service for the newest
timestamp, falling back to History only with an older service. The clock
menu still gets the full list. Monitored commands have a one-minute safety
refresh. If a monitor exits its source returns to a five-second check.
Battery, network and Bluetooth keep their separate five-second schedule.

Keyboard repeats belong to the surface that received the press. Detaching
a monitor or switching focus clears pressed keys and modifiers. The shell
also accepts ISO Left Tab for backwards keyboard navigation.

The grid remembers the last ordinary view in the user state directory.
Ctrl+1 shows all apps and Ctrl+2 groups them by desktop categories. Enter
opens a folder. Escape or Backspace goes back. Ctrl+3 temporarily shows the
installed favourites in dock order. Ctrl+D, the action below the grid and
the +/− on a hovered app pin or unpin it. The small dots mark favourites.
Home and End jump to the first and last item when the search is empty.
Typing searches all apps from any view. Clear the query with × or Escape
to return to that view. Escape again leaves the temporary dock view.

The grid lays out only the visible rows and retains the current search.
The icon cache targets 4 MiB of RGBA data, with room for at least 32
icons and the active viewport. The moving selection, tab highlight and
level indicators follow the desktop animation preference. The media
overlay sleeps between its entrance and fade when the value is steady.

Super+M minimises the focused window. Activate it
from the dock or Alt+Tab to restore it on the current workspace.

Super+Space or "Buscar" opens Spotlight. The dock grid button alone opens
the full application grid (`nodalix-launcher --grid`). Both use installed
desktop entries and the same icon cache and calculator. The engine looks
for the launcher beside its own program. Set `NODALIX_LAUNCHER` to override it.

Use the arrows, Page Up, Page Down, Return and Escape in Spotlight.
It matches applications, open windows and local file names. You can enter words in any
order. Prefixes and contiguous phrases come first. The search field in
Spotlight, the app grid and the LocalSend picker uses NodUI. Ctrl+A selects
the text, Ctrl+Z undoes an edit and Ctrl+Y redoes it.

In Spotlight, click a filter or use Ctrl+1 (Todo), Ctrl+2 (Aplicaciones),
Ctrl+3 (Archivos) or Ctrl+4 (Ventanas). Todo shows up to three matching apps,
three open windows and three files while typing. Aplicaciones lists all
matching apps without starting a file scan. Archivos shows up to 80 files,
including with an empty query. The local filters never submit to the web
or Lumbre. Clear the query with the × button
without leaving the filter. Switching filters keeps the text and resets the
selection. If files arrive just as Return is pressed, a newly highlighted
file waits for a new press. LocalSend always stays in its own file picker.

Ventanas is available when the compositor shares its window list with the
shell. With an empty query it shows every open window, including minimised
windows and other desktops. Type part of the title or the app name and
press Return to focus that exact window. If it disappears, make a fresh
selection. The list lives only for this search session. The grid and
LocalSend picker do not subscribe to window titles.

On demand, a worker inspects at most 12,000 entries under
home, descending four directory levels and skipping hidden entries, build
trees and symlinks. It keeps names in memory only for this invocation.
Both file views respect the names in each directory’s `.hidden` file. A
malformed, linked or oversized exclusion list hides that subtree. In Spotlight,
right-click a file or press Shift+Return to reveal it in Archivador.
Selecting a document opens it with xdg-open. Return on a calculation copies
the result. Choose the web action or press Ctrl+Return to search the web
when enabled. Prefix a question with `?` and press Return, or select Lumbre,
to submit it to the local Lumbre service on 127.0.0.1:47110. The service and
its API token must already exist. Typing alone never submits a query.

With the LocalSend client installed (native or Flatpak), Quick Settings
offers a LocalSend tile. Its main button starts or stops the Nodalix user
unit. Its arrow opens the file picker. Select a file, then choose the device
and confirm in LocalSend. The unit is off by default. It does not own any
independently started copy. Stop other instances first when testing reception.

Apps that only run once per session (most Nodalix apps) reopen on the outer
desktop. Give the engine its own session bus to avoid that:

```sh
dbus-run-session -- ./target/release/nodalix-compositor --spawn ./target/release/nodalix-panel
```

It needs Rust 1.95 or newer and the development files of Wayland, xkbcommon,
EGL, GBM, libinput, libseat, udev, GLib/GIO and PAM (on Arch and CachyOS: `wayland`,
`libxkbcommon`, `mesa`, `libinput`, `seatd`, `systemd-libs`, `glib2`, `pam` and `dconf`).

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

### Per-monitor layout for the native session

In a native session open Settings → Displays (`nodalix-settings display`).
Select a screen in the diagram or by connector. Choose the order, alignment
and scale. Pick a resolution and refresh rate for each connected screen.
Apply previews the changes immediately and opens a 20-second
confirmation. Keep changes commits the live layout and saves it for later
sessions. Escape, closing the page or choosing Revert settings cancels the
preview. Reload refreshes the connector list when there are no unsaved edits.
GNOME sessions keep using Mutter and its timed confirmation.

The native compositor owns the deadline. It restores the previous profile
and connector order on timeout, disconnect, screen lock, seat switch or a
hardware rescan. A private Unix socket beside the Wayland display carries a
bounded profile and the decision on the same connection. It accepts a single
trial at a time. Only a pending trial needs a timer. The compositor reads no
paths from clients. Settings checks the original file before previewing and
before confirming. A write failure after confirmation leaves the new layout
active for the session and shows a warning.

The compositor reports the available resolutions, refresh rates and automatic
scale per mode. Drag one display onto another in the diagram to reorder
connected screens.
Escape cancels the drag. The Position selector also works with the keyboard.
Disconnected ports keep their slots when dragging. Apply starts the trial.
The diagram follows the selection. Automatic resolution uses
the preferred mode. Changing resolution selects the nearest available rate.
While the page is open, a hardware rescan refreshes the diagram and mode
choices without a restart or a polling timer. Settings follows the selected
connector if still connected. It keeps pending layout and scale edits and
resets only new timings the hardware can no longer display. A rescan during
a trial cancels it. Applying the remaining edits requires confirmation again.
The compositor sends a snapshot and registers the watch together. It closes
up to 16 one-shot subscriptions after a scan, even with no screens left.

Older sessions can answer a manual query. Without a mode catalog, Settings
falls back to the first advertised DRM
size and estimates the automatic scale at 100%. This fallback only edits
logical arrangements. The editor keeps disconnected entries, custom scales
and comments. It leaves malformed and symlinked files alone and checks for
external edits before replacing a profile. If two cards use the same port
name, select a card with `NODALIX_DRM_DEVICE` before editing the layout.

At login the compositor looks for `nodalix/screens.conf` under the absolute
`XDG_CONFIG_HOME` directory, defaulting to `~/.config`. An example with
a laptop on the left and a denser external display on the right follows.

```text
row center
eDP-1 auto
DP-1 1.5 3840x2160@59940
```

The first line chooses `row` (left to right) or `column` (top to bottom),
then `start`, `center` or `end` on the other axis. The first connected port
in the list is the fallback screen. Additional displays follow in connection
order. Use the connector names logged by the compositor. A numeric scale
from 0.5 to 4 takes precedence over `NODALIX_SCALE`. With `auto` or no
scale the global setting or the DPI estimate applies. Blank lines and
comments beginning with `#` are ignored. Invalid entries, duplicates, files
over 16 KiB or more than 64 ports discard the whole profile. Without a usable
profile the default is `row start` in connection order. Hand edits load
at login. The optional third field specifies physical pixels and integer
millihertz. For example, 59940 means 59.94 Hz. Omit it for the preferred
mode. An unavailable saved timing falls back to the preferred mode at login.

A preview only accepts timings advertised by the connected monitors. The
compositor stages lighter modes first and unwinds partial failures. A new
timing must produce a frame with the requested mode within three seconds
before the confirmation countdown can begin. A failed trial restores the
actual previous modes, including when a saved mode was unavailable. The
screen may briefly go dark during a physical mode switch.

Super+Ctrl+Arrow moves the focused window to the adjacent display on the
native desktop. In the overview this moves the selected window. The shortcut
is left to applications on a single screen. Reconnecting displays updates
positions of visible, minimized and parked windows and their saved floating
rectangles. The pointer follows a surviving monitor. A removed monitor's
windows return to the first work area, keeping local offsets where they fit.

## X11 programs

Both session packages install Xwayland and
[xwayland-satellite](https://github.com/Supreeeme/xwayland-satellite).
The compositor reserves a display at login and launches the bridge on the
first X11 connection, including requests from Steam. A launch failure or
early exit re-arms the same display after a short delay, up to three
consecutive attempts. A stable run resets that limit. The bridge draws
X11 title bars. Set `NODALIX_XWAYLAND` to test another satellite binary.

For an X11 launch problem, check `pacman -Q xorg-xwayland xwayland-satellite`,
`printenv DISPLAY`, and the session journal for messages containing
`X11 support`. A terminal opened before the session started may still have
an older display in its environment.

## Dock

`nodalix-dock` shows pinned applications, the other open ones after a line, and the button of
the application view. The themed application grid and home trash stay fixed
on every page. Click the bin to open Archivador or right-click to request its
normal empty-trash confirmation after the listing loads. The shell never deletes
files. The `show-trash` switch in Settings hides the bin on all displays.
When hidden, the dock stops checking the trash directory. Showing it refreshes
the status immediately. While visible, it checks every two seconds and redraws
only when the empty or full state changes.

A click starts an application or brings it forward, and
cycles through its windows when it is already in front. Middle-click opens
another window. Right-click lists the windows by title and shows a pin or unpin
action for installed apps. The dot marks the active window. Arrows page through
more than five windows. Moving the pointer off the menu and dock dismisses it. Drag pinned apps to change
their order. Targets shrink to 40 logical pixels on a crowded screen, then
arrows expose the rest. The launcher stays in place. Drop on an arrow to
move a pin across a page boundary. An uninstalled app keeps its slot.
The dock reads explicit GNOME favourites until the first edit. Changes go to
`/os/nodalix/shell/favorite-apps` in dconf, including an empty list. It never
writes to the old desktop's preferences. The engine slides it away
while the window in use needs its place; push the pointer against the bottom
edge to call it back. Every screen has its own bar and dock, each gives way on
its own, and the application view and the cards open on the screen the pointer
is on. On the real screens it starts with the engine; inside a
window add `--spawn ./target/release/nodalix-dock`.

In the native session, Settings → Desktop and dock controls the resting icon
size (28–64 logical pixels, 44 by default), magnification, names and running
marks. The primary click can cycle windows (the default), minimize the active
window or open the chooser for an app with multiple windows. With one window,
the chooser mode activates it directly. Each output fits the icon size to its
width independently. The dock reads
`os.nodalix.dock` once at startup and applies monitor events without starting
another process for each slider step.

Magnification follows distance from the pointer, with Subtle, Standard
(default) and Strong settings. The wave settles on elapsed time and stops
requesting frames at rest. Reduced motion clears it immediately. Fullscreen
applications keep the bottom edge until the overview opens or fullscreen ends.
The window chooser, pin controls and trash menu use a retained NodUI tree
for the visible page. Title and focus changes update in place. A change to
the targets cancels a held press.

The panel, dock, launcher and notifications reload theme artwork on a change
between Glass, Flat or a custom theme. Dock targets stay put during hover and
press, and the launcher staggers its first rows for at most 266 ms. The active
workspace mark slides between fixed targets. Reduced motion keeps the labels
and active indicators without moving the icons.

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

On short screens the controls scroll below the fixed Settings and power buttons.
Use the wheel, Page Up, Page Down, Home or End. Opening the power menu shows
its first entry. The password field scrolls into view when first requested or
after a refused connection.

The arrow beside volume opens the playback mixer, outputs and inputs. Each
application has a mute button and a volume slider. Moving a slider keeps the
current mute state and channel balance. When an application has several
streams, the slider shows the highest channel level, capped at 100%, and
sets the peak of each stream. Notification sounds are excluded.

When two or more outputs are available, press the output beside an application
to send its current streams to a different device. For example, keep music on
the speakers and move a call to headphones. “Varias salidas” means the streams
are split across devices. The dot marks a confirmed destination. Escape folds
the chooser. “Salida general” still changes the system default.

The chooser uses Pulse sink indices, independently of wpctl's device IDs. It
closes when the devices or the application's streams change. A move rechecks
the stream group and the destination, skips streams already there and stops
on the first rejected command. Moves are per stream, so the list is read back
even after a partial failure. The Shell does not save routing preferences.

The mixer uses the PulseAudio interface of PipeWire. It reads playback streams
when the list opens and on changes. Before writing, it checks that the streams
still belong to the same application. If a target has changed, it refreshes
the list and asks for a new gesture. No names or volume settings are saved
by the Shell. The master volume and device controls work independently.

On Wi-Fi, the networks in reach: one that needs nothing is joined with a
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

The date in the middle of the bar opens `nodalix-clock` with notifications beside
the month. The list follows arrivals, replacements and dismissals while the
menu is open. Ctrl+F searches by application, title and body. Pick a result
with the arrow keys. The small arrow on each row or Ctrl+Enter in the search
field shows the full stored text without opening the application. Page Up,
Page Down, Home and End scroll the text. Escape goes back to the same search.

Pressing the row or Enter uses the application's default action when present.
Otherwise it opens the text. The cross dismisses one notice. "Borrar" is
available only with no search filter and dismisses the listed notices.
The service gives each replacement a fresh key, so a delayed click cannot
act on the replacement. The previous History interface remains available.
`nodalix-notifications` keeps at most fifty notices in memory for the session
and excludes transient notifications.

A dot marks days with events. Pick a date to see its agenda, or use the arrow
keys for days and weeks, Page Up/Down for months, Home for today and Enter to
visit that day in Calendar. Ctrl+N or "Nuevo evento" opens a draft for the
selected date. The user must confirm it in Calendar. On narrow screens the month,
agenda and notices share a single column. Neither action changes the saved view.
In the agenda, F5 or the refresh button requests the same six weeks again,
including after a timeout or a partial read. Repeated clicks share one request.

The optional reader installed by the Calendar package at `/usr/lib/nodalix/agenda`
takes the first visible date as YYYYMMDD. It reads visible Evolution calendars
as the session user. The pipe carries six weeks of local time slots and titles,
with no notes, locations or account IDs. Private series are shown as busy.
A missing reader or a six-second timeout leaves the month and notices usable.
A partial result (including over 32 events in a day) is marked as incomplete.
Changing months or closing the menu stops the reader. No service is kept alive.

## Media keys

The keys of volume, microphone, screen and keyboard light, and playback are taken by the
engine, which starts `nodalix-osd` with what was asked. It turns the sound with
`wpctl`, the light through logind and the player over MPRIS, and shows a pill
with the new level for a moment. Holding volume or light goes on stepping.

The keyboard light also has a quick settings slider and an on/off button.
Only a readable `kbd_backlight` or `*:kbd_backlight` LED with a positive maximum
enables it. If several qualify, the first by name wins. The two brightness keys
step through hardware levels and the switch toggles once between off and full.
The keyboard can go all the way to zero. On the display, quick settings always
keep at least one hardware step. Both go through the active session's logind
interface. No direct writes to sysfs or additional privileges are needed.

## The lock screen

Open **••• → Bloqueo** on the desktop before locking. Choose the clock size,
hide the account name and initial, or enable battery, UTC, local weather and a
short public message. The weather line uses the latest reading from Tiempo
and expires after an hour. It omits location and does not issue requests from
the lock process. A small display prioritizes the authentication form.

Super+L (Alt+L in a window), or "Bloquear" among the ways to stop, locks the
screen with `nodalix-lock`, which speaks ext-session-lock. While locked the
engine draws and listens to nothing else; only changing console and the media
keys still work. If the lock's program dies the screen stays locked and the
engine starts another, up to three times, after which Super+L starts it again.
The password is checked by PAM with the rules of `data/nodalix-lock.pam`, to be
installed as `/etc/pam.d/nodalix-lock`, and with those of logging in where they
are not. Quick settings asks for suspend only after the lock client confirms that
the compositor has covered the screen. A missing client, an early exit, an
unexpected reply or three seconds without confirmation cancels the request.
A late lock can still cover the screen. It cannot trigger a late suspend.
The separate logind delay inhibitor for external sleep requests is time limited.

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
Archivador owns the independent `nodalix` file chooser. Capture uses its own
D-Bus name and portal descriptor so that both backends can run together.
The session installs the files from `data/portal/`. `nodalix-capture.portal` goes to
`/usr/share/xdg-desktop-portal/portals/`, `nodalix-portals.conf` to
`/usr/share/xdg-desktop-portal/`, the `.service` file to
`/usr/share/dbus-1/services/` and `xdg-desktop-portal-wlr.conf` to
`/etc/xdg/xdg-desktop-portal-wlr/Nodalix`.

## Switching windows

By default Alt+Tab (and Super+Tab) shows the windows of every workspace,
the last used first. A quick tap goes straight to the previous one. The
card fits its output, with up to six columns and four rows. When more windows
are open, only the selected page draws previews. A counter shows the position
in the full list. The arrow keys follow the rows. Home, End, Page Up and Page
Down move through the list. The wheel or a vertical trackpad gesture changes
the selection without scrolling the application underneath. Releasing Alt
or Super accepts the choice. Escape, a click outside the card, locking the
session or unplugging its display dismisses the switcher.

Keep Alt or Super held and press Shift+Return to bring the selected window
to the current desktop. The footer shows where it is and offers the shortcut
for eligible windows on other desktops. The move keeps the monitor and
placement, subject to the active mosaic. Windows with attached dialogs
cannot be moved separately. Regular Return still visits the window.

## Overview

Drag a thumbnail across monitors to move its window. Dropping on the other screen’s
workspace strip also changes its workspace. The × on a thumbnail asks the client to
close normally, so it can still offer to save edits.

In the overview, press 1–9 to visit a desktop, or 0 to return to the
previous one. The strip shows numbers where there is room. Ctrl+click a
thumbnail or press M on the highlighted window to mark or unmark it.
Ctrl+A marks all visible windows on this desktop across monitors.
Escape cancels a drag first, then clears the marks. Delete and the close
button still apply to just one window.

Press Shift+1–9 or Shift+Page Up/Down to send the selection without
following it. You can also drag a marked window to the desktop strip.
Groups keep their stacking order and monitor positions, subject to tiling
when you visit the destination. Include a dialog and its parent together.
A missing member or a replaced drop target cancels the transfer. Switching
desktops clears the marks. The native Multitasking settings page lists
the shortcuts under Window shortcuts.

The Super key alone, or Super+W, shows the windows of the workspace side by side
and every workspace above them. Click a window to go to it, a workspace to show
it, or empty room to leave. Drag a window onto a workspace to send it there.
Press Space to enlarge the selected window in place without activating its
client. Use the arrows, Tab or Shift+Tab to compare live windows, Return to
activate one, Space or Escape to return to the grid. Delete asks the client
to close normally. The remaining windows glide into their new positions.
Dropping on a different workspace or cancelling a drag keeps the grid open.

The wheel and a two-finger swipe work horizontally or vertically. High
resolution wheels accumulate fractional detents. A continuous swipe
changes one desktop before the next gesture, even if it has momentum.
Page Up and Page Down also switch desktops. Shift+Page Up or Shift+Page Down sends the selected window to
that workspace without following it. Shift+Arrow sends it to the neighbouring
monitor in that direction, even when the monitor is empty. Escape during a
drag cancels the gesture and keeps the overview open. Inside a window of
another desktop only Alt+W opens it.

The compositor reuses the visible layout for pointer motion. Workspace
transitions reuse the previous layout and the original parked surfaces
until the slide settles. Locking clears previews. All transitions respect
the desktop animation setting and `NODALIX_ANIMATIONS=0`.

## Input and display scale

The grid moves one row per physical wheel notch. High-resolution wheels
can move part of a row. Touchpad gestures keep their pixel deltas.
The dock keeps room for its context menus before a secondary click so
the EGL buffer and pointer targets do not change size when a menu opens.

The session passes the cursor theme, size and search path to new programs,
the X11 bridge and D-Bus activation. It runs the packaged synchronization
helper for runtimes that only see per-user icons. Mouse settings and
Appearance share a size setting with a 28-point default. A client that
draws a custom surface still controls its artwork. The shell uses the
output's preferred fractional scale when both protocols are available.

## Wallpaper and blur

**Pliegue** is the 3840×2160 default desktop artwork. The executable carries the same JPEG
as the system package, so even a standalone build with no settings service or
an unreadable personal image can draw it. Choosing no picture is respected.
Video playback follows the source cadence up to 60 frames per second, with
a maximum long edge of 1920 pixels. The worker recycles frames and keeps
only the latest pending image. Lock and blur use the static poster.
The panel, overview and lock use a softened copy of the active picture.
The wallpaper worker prepares a premultiplied strip for the panel to fade
into the picture in one pass. Menus can also blur the windows below them.

The engine draws the desktop's wallpaper (JPEG, PNG or WebP;
`NODALIX_WALLPAPER` names another file) and makes a blurred copy of it once, off
the main thread. Both panel tint and wallpaper blur fade down to zero. The
lock always uses the wallpaper and never samples windows. For search, menus,
authorization, the on-screen display and an overlapping dock, the compositor
filters the underlying area in two passes at quarter resolution and reuses
it until the scene changes. A sliding sheet or dock uses one sampling area
for its entire path. The rounded mask moves over the filtered texture.
The filter alternates between two working textures, leaving earlier frames
untouched. The soft picture is the fallback. Set
`NODALIX_BLUR=0` for opaque controls and no live filter.

## System accent

Choose a colour in **Settings → Appearance → Accent color**. Reset restores
the distribution default. The nine choices use the existing
`org.gnome.desktop.interface accent-color` preference. The shell, window
manager and native apps follow it while running, including when an app
has its own light or dark preference.

In **Settings → Appearance → App icons**, both Nodalix Glass and Nodalix
Flat start with **Original colors** and **Automatic**. Select **System
accent** to tint the application artwork. Switch back to **Original colors**
to keep each app recognisable while controls and folders follow the accent.
Automatic follows the desktop. **Light** or **Dark** pins the icon variant
independently of windows. Both choices survive a switch between bundles.

The session stores these choices in `os.nodalix.appearance` as
`app-icon-color` and `app-icon-mode`. The two native renderers apply them
when loading icons. They keep the light originals unchanged on disk, use
separate dark palettes for the two styles and leave third-party logos alone.

The Nodalix session also supplies `org.freedesktop.appearance` →
`accent-color` through the settings portal. Apps that follow the portal
can read the sRGB triple and watch for `SettingChanged`. The GTK backend
still provides the other settings. To check a running session, run this
command before and after changing the colour.

```sh
gdbus call --session --dest org.freedesktop.portal.Desktop \
  --object-path /org/freedesktop/portal/desktop \
  --method org.freedesktop.portal.Settings.ReadOne org.freedesktop.appearance accent-color
```

## Snapping and automatic tiling

Drag a window to a side of the screen for half of it, to the top to maximise, or
towards an end of a side for a quarter. The hint follows the new target from
its current position. Releasing places the window on the previewed output,
even while most of the window still crosses the boundary. New windows prefer
the display under the pointer.

Keep holding at the top and move down into the layout strip to place a
floating window in a half, third, two thirds or a quarter. The outline shows
the exact destination. Dimmed zones do not fit the client's size limits.
Release between zones to leave the window floating, or press Escape to turn off
snapping for the rest of the drag. The strip wraps on narrow displays.
Releasing directly on the top edge still maximises a resizable window that fits.

Super+Shift+Left or Right cycles from the outer third to the wider two
thirds and then to the centre, skipping unavailable sizes. Super+Down returns
to the original floating size. In the overview the same shifted arrows keep
moving the selected window between displays.

### Automatic mosaic

Choose **Mosaico automático** in Quick Settings or press Super+T. The
compositor shares its confirmed state with each open panel through the
shell-only Wayland protocol in `data/nodalix-mosaic-v1.xml`. It sends updates
only on changes or in reply to a request. Another compositor without the
protocol will not show the control.

The arrow on the tile opens **Ajustes → Multitarea**. In the native
launcher, type `mosaico`, `gestos` or `multitarea` under **Todo** to get
the same local shortcut when Settings is installed. The native session
shares `os.nodalix.multitasking` with Settings. Quick Settings and Super+T
save the same choice across logins. A legacy opt-in is imported only if
there is no saved native choice. At startup `NODALIX_TILING=1` or `0` can
override the saved choice without changing it. Nested trials keep toggles
local. With an older installation missing this schema, the compositor uses
the previous preference and session-only toggles.

You can limit Alt+Tab and Super+Tab to the current desktop. Minimised
windows are then included only on the desktop where you minimised them.
The dock still offers all windows. Three-finger gestures can be disabled
or reversed horizontally without changing how the overview opens.

Each monitor on each desktop has its own layout of up to eight windows.
The planner keeps user splits where possible, then tries different rows,
columns and groupings. It first reserves two thirds of the original floating
width (320–640 logical pixels) and half its height (240–360). A second pass
can lower these allowances to 480 × 288 for large windows. Neither pass can
override an application's declared minimum. Only first maps can open another
desktop. If the new window cannot share this screen it opens on the empty
desktop with a short notice. Super+0 returns to the previous desktop.
Turn off **Usar otro escritorio si falta espacio** to let the new window
float on the current desktop without disturbing its neighbours.

Wayland does not expose a client's internal tabs. Terminal, Archivador and
Editor use a common NodUI strip that compresses inactive titles and scrolls
the selected tab into view. A change to a client's size constraints triggers
a reflow. Existing windows that cannot fit after a resize stay on their
desktop and float. Dialogs, fixed-size tools and windows capped below the
available area stay out. Turning the mode off restores floating rectangles,
including those of minimised and parked windows.

Drag a tile to exchange or split, and resize its edge to move the shared
divider. Super+Shift+Space takes the focused window out or brings it back.
In a native session, Super+Alt+Arrow focuses an adjacent tile. Add Shift
to exchange their places, subject to the same size limits.

Super+1 through Super+9 switches directly to an existing desktop, including
the empty last one. Add Ctrl to send just the focused window and stay on
the current desktop. Super+0 switches back to the last desktop if it still
exists. These number keys remain available to apps in a nested window.

On a native touchpad, swipe three fingers left for the next desktop, right
for the previous one, up for the overview or down to dismiss it. The scene
follows horizontal movement. The workspace and keyboard focus change on
release. Pull back to cancel. A single swipe never skips a desktop or wraps.
The Shell defers to pointer grabs and constrained pointers, including games.
A stationary gesture does not request frames. With reduced motion enabled
the switch is immediate on release.

### Moving a window across desktops

Drag a title bar or use Super + left drag. A quick release at a side keeps
the normal snap or mosaic drop. Hold against the middle of an **outside**
left or right edge for 420 ms by default. In Multitasking you can choose
260, 420 or 650 ms, or disable this transfer while keeping ordinary snapping.
A small map shows the destination, the other
windows and the proposed slot. Release when it says **Suelta para mover**.
Moving away disarms the transfer. Escape cancels the offer and returns
the window to its starting position on release. The corners and seams
between monitors keep their usual behaviour.

The destination desktop follows the window. Super+0 goes back, even after
moving the last window out of a desktop. The empty origin is kept for one
navigation. With the mosaic enabled, the planner tests the new layout before
committing it. If the neighbouring desktop cannot accept the window, the
map offers the unused final desktop and explains why. A floating window
keeps its size and enters from the other side at the drag height. A modal
dialog stays with its parent. With reduced motion, the same hold and
confirmation work without animated frames.

## Animations

A window rises eight logical pixels as it opens. Closing shrinks and fades
the current image. Minimising curves towards the centre of the dock on the
window's monitor. Restoring mid-flight picks up the last displayed position,
size and opacity. The client and its shadow scale together, with the input
area kept at its destination. Locking discards outstanding window snapshots.
Maximising, restoring, snapping to an edge and arranging the mosaic take a
window from where it was to where it goes. A change of workspace slides and the
application view fades in. Reversing a slide to the workspace just left
preserves the position and opacity of both desktops. The compositor samples
the Nodalia Design curves once for the workspace pair and wallpaper in
each draw cycle. Windows, panels, blur strips and outputs share that clock.
They follow the desktop's "reduce animations" setting, and
`NODALIX_ANIMATIONS=0` turns them off.

## Keys

On the real screens the shortcuts use **Super**. Inside a window they use
**Alt**, because the outer desktop keeps the Super key for itself; the table
shows that case.

| Keys | Action |
|------|--------|
| Alt+Space | Open or close Spotlight |
| Alt+W, or Super alone on the real screens | Open or close the overview |
| Alt+Return | Open a terminal (`NODALIX_TERMINAL` chooses which) |
| Alt+Left, Alt+Right | Tile to half of the screen |
| Alt+Shift+Left, Alt+Shift+Right | Cycle outer third, two thirds and centre |
| Alt+T | Automatic tiling on or off |
| Alt+Shift+Space | The window in use out of the mosaic, or back in |
| Alt+Up, Alt+Down | Maximise, restore |
| Alt+Shift+Up, Alt+Shift+Down | Upper or lower quarter on the current side |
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
them, plugging and unplugging, changing console and tap to click. On-demand X11 support
through xwayland-satellite. Programs can hold the mouse, as games do.

## What is missing

A second graphics card, arbitrary monitor positions, suspend and per-window
menus for applications sharing an X11 bridge.

## What only the shell may do

Drawing over everything, seeing the list of open windows and of workspaces,
taking pictures of the screens, reading the clipboard with no window and
locking the session are offered only to Nodalix's own programs: the engine looks
at which file each program that connects is running. Anything else is not told
that those exist. To use another bar or launcher, start the engine with
`NODALIX_OPEN_SHELL=1`, which lets every program in.

## Check it

From the repository root, `bash tools/test-nodalix-compositor.sh` also checks
the real panel, dock and launcher under Xvfb on Linux. It requires xdotool,
xorg-server-xvfb, xorg-xauth, dbus and Mesa software rendering in addition to
the build dependencies. It runs under a regular account.

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```
