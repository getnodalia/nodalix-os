# Text Editor

The text editor of Nodalix OS (`os.nodalix.Editor`, "Editor de texto"), in Rust with
[Nodalia UI](https://github.com/getnodalia/nodalia-ui).

## What it does today

- **Tabs and windows.** Opening a file from the app, by drag and drop or from the command line
  (`nodalix-editor +30 main.rs`) opens it in a tab; a file that is already open is brought to the
  front instead. New window, reopen the closed tab, and the files that were open come back the next
  time (which can be turned off).
- Syntax highlighting chosen by file name or first line, or picked by hand, with colours that follow
  the light or dark theme; line numbers, current line, matching brackets, auto indent, smart Home
  and backspace, tabs that insert spaces (except in Makefiles). Lines wrap by default. Zoom with
  Ctrl +, Ctrl −, Ctrl 0. The status line shows line and column, encoding and line ending, and the
  language.
- Cursor movement, single-step deletion and soft wraps follow extended grapheme clusters.
  The editor uses the same tab stops for mouse hits and painting, retaining scalar offsets
  for search and selections and byte offsets for syntax highlighting.
- **Find and replace** (Ctrl+F, Ctrl+H): matches are highlighted and counted as you type, Enter or
  Ctrl+G goes to the next, case sensitive on request, replace one or all. Ctrl+L goes to a line.
- **Command palette** (Ctrl+Shift+P) with everything the editor does.
- **Saving cannot damage a file.** The text is written to a temporary file in the same folder, then
  renamed over the original, so a crash or a full disk leaves the old file whole. Read, write and execute permissions
  are kept. A symbolic link stays a link, and saving through a broken link fails.
  Concurrent saves use separate temporary files. The line endings (LF or CRLF) and the byte-order mark the
  file had are written back as they were.
- **It does not overwrite another program's work.** If the file changed on disk since it was read,
  saving asks: cancel, save under another name, or overwrite.
- Closing a tab or a window with unsaved changes asks: cancel, discard, save. A dot marks what has
  changes.
- Printing, to a printer or a PDF.
- Reading and writing happen off the main thread. Files over 64 MB are refused; over 5 MB the
  highlighter is switched off so that typing stays quick. A file that is not UTF-8 text (an
  image, a program, text in an old encoding) is refused with a message rather than opened and
  damaged.

Not done yet: a choice of encodings, spell checking, selecting mixed right-to-left and left-to-right
text (the highlight does not follow it), screen reader access to the contents of the text, the icon
of its own (`os.nodalix.Editor` in `nodalix-icon-theme`; the window uses the theme's text editor
icon until then).

## Layout

| Crate | What it is |
| --- | --- |
| `crates/editor-core` | Files (line endings, BOM, changes on disk, atomic saving), the text buffer with undo, wrapping and highlighting. No interface; unit tested. |
| `crates/editor` | The Nodalia UI application. |

```sh
cd apps
cargo test -p editor-core -p nodalix-editor
cargo run -p nodalix-editor -- file.txt
```

`licenses/syntax-definitions.md` lists the licences of the syntax definitions and themes compiled
in; a test fails when it no longer matches them.

Packaged as `nodalix-editor` by `packaging/nodalix-native-apps/`.
