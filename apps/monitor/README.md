# Nodalix System Monitor

The system monitor of Nodalix OS, written in Rust on
[Nodalia UI](https://github.com/getnodalia/nodalia-ui) in the
[Nodalia Design Language](https://github.com/getnodalia/nodalia-design).

It replaces GNOME System Monitor and does the same three jobs:

- **Processes**: every process with user, CPU, memory, threads and state; search, sort by any
  column, end, force quit, stop and continue the selected one.
- **Resources**: CPU (total and per core), memory, swap and network, as graphs of the last minute.
- **File systems**: mounted disks with used and free space.

## Layout

| Crate | What it is |
| --- | --- |
| `crates/monitor-core` | Reads `/proc` and the mount table. No interface; every parser takes text and is unit tested. |
| `crates/monitor` | The application. Its window is driven in tests without a display. |

## Build and test

See `../README.md` for how to build and test the native apps.

Every colour in the app comes from an NDL token. The icons of the processes are those of the
desktop's icon theme (`../crates/nodalix-icons`).

`NODALIX_MONITOR_PAGE=resources|disks` opens the app on that page, for screenshots and tests.
