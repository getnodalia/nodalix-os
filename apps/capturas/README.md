# Screenshot

The screenshot app of Nodalix OS (`os.nodalix.Screenshot`, "Capturas"), in Rust with
[Nodalia UI](https://github.com/getnodalia/nodalia-ui). The directory is named `capturas/` after
the Spanish name, like `ajustes/` and `archivador/`.

## What it does today

- **Entire screen** or **Area or window…**, with an optional delay of 3, 5 or 10 seconds (the
  window counts down, then closes before the picture is taken, so that it is not in it).
- The picture is taken by the desktop itself through the screenshot portal
  (`org.freedesktop.portal.Screenshot`), so it works the same on Wayland and X11 and does not
  need the app to read the screen. "Area or window" opens the desktop's own picker.
- The file goes to `Pictures/Screenshots` (the Pictures folder the user has chosen, if they have),
  named `Screenshot from 2026-12-19 01-30-05.png` or `Captura de pantalla del …` in Spanish. No
  colons in the name, and a name that is taken gets `(2)`, so nothing is ever overwritten.
- Then the picture is shown with: *Copy* (to the clipboard), *Open in Preview* (Vista), *Show in
  folder* (selects it in Archivador through `org.freedesktop.FileManager1`) and *Move to trash*.
- From the command line, for a shortcut such as Print: `nodalix-screenshot --screen` or
  `nodalix-screenshot --area`, with `--delay=N`. The picture is taken at once, and the window
  appears afterwards with the result.
  A process with no window takes it, asks an open window to close first, and then opens the
  window on the result.
- If the portal is missing or refuses, the window says so instead of doing nothing.

Print runs `nodalix-screenshot --area` (a shortcut the login migration adds; Super+Shift+4 stays
with the desktop's own picker). The icon, `os.nodalix.Screenshot`, comes with `nodalix-icon-theme`.

Not done yet: recording the screen and drawing on the picture.

## Layout

| Crate | What it is |
| --- | --- |
| `crates/capturas-core` | The file name, the folder, not overwriting, moving the file, the command line. No GTK; unit tested. |
| `crates/capturas` | The application and the portal call. |
| `../crates/nodalix-nui` | The window, theme and dialogs shared by the Nodalia UI apps. |

```sh
cd apps
cargo test -p capturas-core -p nodalix-screenshot
cargo run -p nodalix-screenshot
```

Packaged as `nodalix-screenshot`; see `apps/README.md`.
