# Notes

Notes for Nodalix OS (`os.nodalix.Notes`, "Notas"), in Rust on
[Nodalia UI](https://github.com/getnodalia/nodalia-ui) with the
[Nodalia Design Language](https://github.com/getnodalia/nodalia-design).

**A note is a Markdown file** in a folder (`Documents/Notas` or `Notes` by default, changeable), so
any editor, backup or sync service can handle them. There is no database.

## What it does today

- Folders, search, pinned notes; notes are saved as you type and the file takes the note's title.
- Markdown is drawn while you write, and its signs hide away from the line you are on: the first
  line is the title, then headings, bold, italic, highlight (`==`), struck out (`~~`), code,
  quotes, bullets and checkboxes. Boxes are ticked with a click and lists continue on Enter.
- `[[Links]]` between notes, completed as they are typed, with the list of notes that link to the
  open one; web addresses open in the browser.
- Pictures: pasted, dropped or chosen, kept in `adjuntos/` (or `attachments/`) beside the note.
- Tables, drawn as tables and written as Markdown: Tab moves between cells, Enter adds a row and
  Enter on an empty row ends the table.
- Drawings: drawn inside the note with pens, a highlighter and an eraser, kept as SVG files beside
  it, so any other program shows them. A click on one draws on it again.
- A file changed elsewhere is not overwritten: your version is saved beside it. Deleting moves to
  the trash.
- Printing through the desktop portal, a second launch opens the file in the running window, and
  the desktop's light, dark, contrast, text size and animation choices are followed.

Not done yet: other attachments, pen pressure, text in drawings, pictures on paper, Apple Notes (no way
to reach them), an icon of its own.

| Crate | What it is |
| --- | --- |
| `crates/notas-core` | The folder, the files and the Markdown spans. No interface. |
| `crates/notas` | The Nodalia UI application. |

Its tests drive the window without a display. Building needs Rust 1.95 or later, Pango, Cairo,
GLib and fontconfig; running needs OpenGL.

Packaged by `packaging/nodalix-native-apps/`; see `apps/README.md`.
