# Vista

The file viewer of Nodalix OS, in Rust on Nodalia UI with the
[Nodalia Design Language](https://github.com/getnodalia/nodalia-design) (no GTK widgets). It is two things in one window: the viewer for photos, PDFs, video, audio and text,
and the preview Archivador opens with the space bar (the way Quick Look works on a Mac).

## What it does today

| Kind | How it is shown |
| --- | --- |
| Images | Everything the system's image loaders decode (GdkPixbuf) (PNG, JPEG, WebP, AVIF, HEIF, SVG, TIFF, BMP, GIF as its first frame). Fits the window; Ctrl + wheel, pinch, `+` / `-` zoom; `0` fits, `1` shows the real size, a double click toggles; drag to pan. The *Edit* button opens a toolbar: rotate and flip, crop (drag, then *Apply crop*), brightness / contrast / saturation with a live preview, resize with the proportions kept, and drawing with a pen, arrows, boxes, ovals and text in a colour of your choice. Every step can be undone and redone (Ctrl+Z, Ctrl+Shift+Z); Ctrl+S writes the file back (PNG, JPEG, WebP, TIFF, BMP), *Save as…* writes another, and a picture in a format that can't be written (SVG, HEIC, AVIF) is saved as a new PNG. Closing with changes not saved asks first. |
| PDF | Poppler. Pages fit the window and scroll in one column, each drawn only when it comes into view; zoom; a strip of small pages (F9) to jump by; search (Ctrl+F) through the whole document with every result lit and a count; select text with the pointer (a double click takes a word, a triple click a line) and copy it. A selection offers *Highlight*, *Underline* and *Strikethrough*, and the pencil button puts a note on the page; they are written into the PDF itself (Ctrl+S, or *Save as…*), so any other reader shows them, and Ctrl+Z takes back the last one. The pages themselves can be changed too: *Page* in the menu, or a right click on a small page, turns it a quarter turn either way, deletes it, or puts the pages of another PDF in after it, and dragging a small page in the strip moves it. Each step can be undone with Ctrl+Z and nothing reaches the file until it is saved (the changes are made by `lopdf`, with the page tree flattened first so a page that inherits its size or turn from its parent keeps it). Closing with marks or page changes not saved asks first. A password-protected PDF says so instead of failing. Degenerate or enormous pages are refused. |
| Video and audio | GStreamer (`playbin`), with the frames drawn in the window. Plays on its own, with play, position and volume controls. Moving to another file stops it. The *Edit* button on a video (shown when `ffmpeg` is installed) opens two handles to choose a start and an end, with the frame under the handle that moved and the time of each; *Save trimmed copy…* writes the piece to a new file (never over the original) with `ffmpeg`. The piece is copied, not encoded again, so it is quick and loses nothing, but it can only begin on a key frame: a video with few of them starts a little early. |
| Text and code | The text view the Text Editor uses (`nodalix-code`), read only, highlighted by file name and type, with line numbers; prose wraps and code does not. Only the first 2 MB are read, and the window says so. Binary files (a NUL byte, or mostly control characters) get a card, and UTF-16 with a byte-order mark is decoded. |
| Folders | A card with how many items are inside. |
| Anything else | A card with the icon, type, size, date and an *Open* button. |

**Flipping through.** Start it on one file and the arrow keys walk through the files next to it
in the folder, in natural order (hidden files and folders left out); start it on several files
and it walks through those. A file can be dropped on the window, or chosen with Ctrl+O.

**Keys.** Space or Escape close it (Escape leaves full screen first), Left and Right go to the
previous and next file, Return opens the file in its own app, `F` or F11 is full screen (the
header comes back when the pointer goes to the top), Page Up / Page Down move through a PDF.

**One window.** Starting it again hands the new files to the window that is open, so pressing
space on another file in Archivador replaces what is showing instead of piling windows up.

Everything slow runs off the main thread (reading the file, decoding the picture, counting a
folder); a late answer for a file already left behind is dropped, and a spinner shows only if
loading takes more than a quarter of a second.

Not done yet: animated GIFs, selecting across pages, deleting marks that were already in a file,
trimming audio, cutting a video exactly (it would have to be encoded again), keeping a photo's
EXIF data when it is saved after an edit, EXIF in the information, listing what is inside an
archive, a password prompt, and an icon of its own (`os.nodalix.Vista` in `nodalix-icon-theme`).
The text view does not give its text to screen readers yet.

## Layout

| Crate | What it is |
| --- | --- |
| `crates/vista-core` | Which preview a type gets, reading text safely, the list of files to flip through, the pixel arithmetic of picture editing (turning, flipping, cropping, adjusting), the page operations on a PDF file (`pdfpages.rs`: turn, delete, move, insert, with `lopdf`), cutting a video (`trim.rs`: what a cut may be, the `ffmpeg` command, the time shown), the geometry of a PDF page (flipping between the file's coordinates and the screen's, joining a selection into lines, walking search results). No GTK; unit tested. Takes folder reading and sizes from `archivador-core`. |
| `crates/vista` | The app: the window (`app.rs`, `app/draw.rs`), pictures and the picture editor (`picture.rs`, `photo.rs`, `pixels.rs`), PDF pages, search, selection, marks and saving (`document.rs`, `pdf.rs`, `markup.rs`), the strip of small pages (`thumbs.rs`), video, sound and the trim handles (`media.rs`). Poppler-rs has no safe calls for text markup and notes, so `markup.rs` reaches them through its `ffi` re-export in two small `unsafe` blocks, with the tests that save a PDF and read it back. |

```sh
cd apps
cargo test -p vista-core                 # no window needed
cargo test -p nodalix-vista              # drives the window without a display
cargo run -p nodalix-vista -- photo.jpg  # needs Poppler, Cairo, GdkPixbuf and GStreamer
```

Strings are English in the source with a Spanish table in `i18n.rs`; a test fails for a
`tr("…")` without a translation.

## Packaging

`packaging/nodalix-native-apps` builds it as `nodalix-vista`, the default for pictures, PDFs,
video and audio.
