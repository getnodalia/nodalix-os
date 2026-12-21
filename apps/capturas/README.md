# Screenshot

The screenshot app of Nodalix OS (`os.nodalix.Screenshot`, "Capturas"), in Rust on GTK 4 with the
[Nodalia Design Language](https://github.com/getnodalia/nodalia-design). The directory is named
`capturas/` after the Spanish name, like `ajustes/` and `archivador/`.

## What it does today

- **Entire screen** or **Area or window…**, with an optional delay of 3, 5 or 10 seconds (the
  window counts down, then gets out of the way before the picture is taken).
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
- If the portal is missing or refuses, the window says so instead of doing nothing.

Not done yet: wiring the Print key to it in the shell (that belongs to the shell, not to the
app), recording the screen, drawing on the picture, the icon of its own (`os.nodalix.Screenshot`
in `nodalix-icon-theme`; the window uses the theme's generic screenshot icon until then).

## Layout

| Crate | What it is |
| --- | --- |
| `crates/capturas-core` | The file name, the folder, not overwriting, moving the file, the command line. No GTK; unit tested. |
| `crates/capturas` | The GTK application and the portal call. |

```sh
cd apps
cargo test -p capturas-core
cargo run -p nodalix-screenshot
```

Not packaged yet; see `apps/README.md`.
