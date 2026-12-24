# Reminders

Task lists for Nodalix OS (`os.nodalix.Reminders`, "Recordatorios"), in Rust with
[Nodalia UI](https://github.com/getnodalia/nodalia-ui).

Lists and tasks live in **Evolution Data Server** (`VTODO`), so local lists and the lists of CalDAV
accounts such as Nextcloud work. The reminders of an iCloud account do **not**: Apple no longer
offers them over CalDAV once an account is upgraded.

## What it does today

- Today (with what is overdue), Scheduled, All, Flagged and Completed, and your own lists with a
  colour each.
- A line at the bottom that understands a day and a time, in Spanish and English: "Llamar a Ana el
  viernes a las 18:00", "Pay rent tomorrow !" (a final `!` flags it), "Regar cada lunes".
- Title, notes, date, time (with a notification), how often it repeats and list; ticking a
  repeating reminder moves it to its next date.

Not done yet: subtasks, moving a reminder by dragging, the icon of its own.

`cargo test -p nodalix-reminders` drives the window without a display or a task server.

## Layout

| Crate | What it is |
| --- | --- |
| `../crates/nodalix-pim` | The store, shared with Calendar (see `calendario/README.md`). |
| `crates/recordatorios-core` | The smart lists and the reading of a typed line. |
| `crates/recordatorios` | The application; `store.rs` talks to the server from its own thread. |
| `../crates/nodalix-nui` | The window, theme and dialogs shared by the Nodalia UI apps. |

Packaged by `packaging/nodalix-native-apps/`; see `apps/README.md`.
