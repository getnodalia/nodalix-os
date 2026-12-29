# Calendar

The calendar of Nodalix OS (`os.nodalix.Calendar`, "Calendario"), in Rust with
[Nodalia UI](https://github.com/getnodalia/nodalia-ui).

It keeps no data of its own. Calendars and events live in **Evolution Data Server**, the same store
the shell's date menu reads and Nodalix's iCloud bridge fills, so what you see in one you see in
the others.

## What it does today

- Month, week and day views, a small month to jump around, search, and calendars you can show,
  hide, create, rename, recolour and delete.
- A line at the bottom adds an event as you would say it: "Lunch with Ana friday at 14:00",
  "Comida mañana a las 14:00", "Gym every monday" (Ctrl+Shift+N).
- Events with title, place, notes, all day or times, repetition and an alarm (Evolution Data
  Server shows the notification). Editing a repeating event asks: this one, or all.
- Events can be dragged: in the week and day views to another time or day (by quarters of an
  hour), in the month view to another day.
- Opens and imports `.ics` files (`text/calendar`).

Not done yet: adding accounts (use Settings), invitations and guests, dragging an event's edge to
change how long it lasts, the icon of its own.

## From the clock

`nodalix-calendar --day YYYYMMDD` opens the day even with a window already running.
Use `nodalix-calendar --new-event YYYYMMDD` to open an unsaved draft for that day.
The desktop forwards one URI (`nodalix-calendar:day/YYYYMMDD` or
`nodalix-calendar:new/YYYYMMDD`) to an existing window. Calendar waits for its
sources on startup. A second request leaves an open editor or typed quick entry
alone. Only saving the form writes an event. Neither action persists the view.

The reader uses one-shot calendar connections without live views. It still fetches the
full contents of each visible source, one at a time, to check privacy across a series.
It retains at most 32 display slots per day, marking an incomplete page.

On Linux the clock integration test needs Xvfb, dbus-run-session, gdbus, timeout and
Evolution Data Server. It starts its own display, session bus and temporary home.

## Layout

| Crate | What it is |
| --- | --- |
| `../crates/nodalix-pim` | iCalendar, recurrence, time zones and Evolution Data Server over D-Bus. Shared with Reminders. |
| `../crates/nodalix-nui` | The window, theme, cards and dialogs shared by the Nodalia UI apps. |
| `crates/calendario-core` | The month grid, how events are placed in a day, moving them and reading `.ics` files. |
| `crates/calendario` | The application. |

```sh
cd apps
cargo test -p nodalix-pim -p calendario-core -p nodalix-calendar
# Against a real Evolution Data Server; it writes calendars, so give it a throwaway HOME.
HOME=$(mktemp -d) dbus-run-session -- cargo test -p nodalix-pim -- --ignored --test-threads=1
cargo run -p nodalix-calendar
```

Packaged by `packaging/nodalix-native-apps/`; see `apps/README.md`.
