# Notes

Notes for Nodalix OS (`os.nodalix.Notes`, "Notas"), in Rust on GTK 4 with the
[Nodalia Design Language](https://github.com/getnodalia/nodalia-design).

**A note is a Markdown file** in a folder (`Documents/Notas` or `Notes` by default, changeable), so
any editor, backup or sync service can handle them. There is no database.

## What it does today

- Folders, search, pinned notes; notes are saved as you type and the file takes the note's title.
- Headings, bold, italic, code, quotes and lists are styled while you write; checkboxes are ticked
  with a click and lists continue on Enter.
- A file changed elsewhere is not overwritten: your version is saved beside it. Deleting moves to
  the trash.

Not done yet: images and attachments, tables, Apple Notes (no way to reach them), the icon of its
own.

| Crate | What it is |
| --- | --- |
| `crates/notas-core` | The folder, the files and the Markdown spans. No GTK. |
| `crates/notas` | The GTK application. |

Packaged by `packaging/nodalix-native-apps/`; see `apps/README.md`.
