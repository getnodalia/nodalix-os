# Text Editor

The text editor of Nodalix OS (`os.nodalix.Editor`, "Editor de texto"), in Rust on GTK 4 with the
[Nodalia Design Language](https://github.com/getnodalia/nodalia-design) and GtkSourceView 5.

## What it does today

- **One document per window.** Opening a file from the app, by drag and drop or from the command
  line (`nodalix-editor +30 main.rs`) uses an empty window if there is one and opens a new one
  if not. A file that is already open is brought to the front instead of opened twice.
- Syntax highlighting chosen by file name and type, a style that follows the light or dark theme,
  line numbers, current line, matching brackets, auto indent, smart Home/End and backspace, tabs
  that insert spaces (except in Makefiles). Lines wrap by default; line numbers and wrapping are in
  the menu. Zoom with Ctrl +, Ctrl −, Ctrl 0. The status line shows line and column, encoding and
  line ending, and the language.
- **Find and replace** (Ctrl+F, Ctrl+H): matches are highlighted and counted as you type, Enter or
  Ctrl+G goes to the next, case sensitive on request, replace one or all. Ctrl+L goes to a line.
- **Saving cannot damage a file.** The text is written to a temporary file in the same folder, then
  renamed over the original, so a crash or a full disk leaves the old file whole. Permissions are
  kept and a symbolic link stays a link. The line endings (LF or CRLF) and the byte-order mark the
  file had are written back as they were.
- **It does not overwrite another program's work.** If the file changed on disk since it was read,
  saving asks: cancel, save under another name, or overwrite.
- Closing a window with unsaved changes asks: cancel, discard, save. The title shows a dot while
  there are changes.
- Reading and writing happen off the main thread. Files over 64 MB are refused; over 5 MB the
  highlighter is switched off so that typing stays quick. A file that is not UTF-8 text (an
  image, a program, text in an old encoding) is refused with a message rather than opened and
  damaged.

Not done yet: tabs, session restore, a choice of encodings, a language picker, spell checking, the
icon of its own (`os.nodalix.Editor` in `nodalix-icon-theme`; the window uses the theme's text
editor icon until then).

## Layout

| Crate | What it is |
| --- | --- |
| `crates/editor-core` | Reading as UTF-8 while keeping line endings and BOM, noticing changes on disk, saving atomically. No GTK; unit tested. |
| `crates/editor` | The GTK application. |

```sh
cd apps
cargo test -p editor-core
cargo run -p nodalix-editor -- file.txt
```

Not packaged yet; see `apps/README.md`.
