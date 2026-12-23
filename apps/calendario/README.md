# Calendar

The calendar of Nodalix OS (`os.nodalix.Calendar`, "Calendario"), in Rust on GTK 4 with the
[Nodalia Design Language](https://github.com/getnodalia/nodalia-design).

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
- Opens and imports `.ics` files (`text/calendar`).

Not done yet: adding accounts (use Settings), invitations and guests, dragging events to move them,
the icon of its own.

## Layout

| Crate | What it is |
| --- | --- |
| `../crates/nodalix-pim` | iCalendar, recurrence, time zones and Evolution Data Server over D-Bus. Shared with Reminders. |
| `crates/calendario-core` | The month grid and how events are placed in a day. |
| `crates/calendario` | The GTK application. |

```sh
cd apps
cargo test -p nodalix-pim -p calendario-core
# Against a real Evolution Data Server; it writes calendars, so give it a throwaway HOME.
HOME=$(mktemp -d) dbus-run-session -- cargo test -p nodalix-pim -- --ignored --test-threads=1
cargo run -p nodalix-calendar
```

Packaged by `packaging/nodalix-native-apps/`; see `apps/README.md`.
