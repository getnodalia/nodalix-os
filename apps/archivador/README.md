# Archivador

The file manager of Nodalix OS, written in Rust on
[Nodalia UI](https://github.com/getnodalia/nodalia-ui), the framework of the Nodalia apps, with the
[Nodalia Design Language](https://github.com/getnodalia/nodalia-design). No GTK widgets draw it and
it is not a theme over Nautilus: it is its own app that follows Nautilus where Nautilus is right
(trash layout, behaviour of cut and paste, sorting) and goes its own way elsewhere.

Each window is a process of its own, so a window that hangs or fails takes no other with it. Each
one keeps its own undo history.

## What it does today

| Area | State |
| --- | --- |
| Browsing | Folders as a list (with a column header that sorts), a grid, or columns (Ctrl+1, 2, 3; one column per folder on the way, and a preview of what is selected: a folder's content, or a card with the file's details), full-colour file and folder icons from the system's icon theme (the user's own folders show their picture), thumbnails (see *Thumbnails*), back, forward, parent, a path bar you can click or type in (Ctrl+L), places and drives in the sidebar with eject, live updates when the folder changes, a status line with the count or the selection. Sort by name, date, size or type, reverse order, hidden files, search in the folder (just start typing) or, with *In subfolders*, everywhere below it (the closest first, each result saying where it is, up to 1000). Folders are read and sorted off the main thread, and a folder that changes redraws only what changed, keeping the scroll and the selection. |
| Editing | New folder, rename, copy, cut, paste (names never overwrite: `name (2)`), move to the trash, delete for good, properties (folder sizes are added up in the background), Open With…, Copy location (Ctrl+Shift+C: the full path of what is selected, one per line, or of the open folder when nothing is selected, as text). Copy, move and delete run off the main thread; a long one shows its progress above the status line, with a button that stops it and leaves no half-written file. |
| Undo and redo | Ctrl+Z and Ctrl+Shift+Z take back and redo what was made, copied, moved, renamed or moved to the trash (the last 50). The history is the window's own. Undoing never deletes or overwrites: what was made goes to the trash, and a move back onto a name that is taken is refused. |
| Archives | Right click, *Extract here* (zip, tar with gzip, xz, bzip2 or zstd, 7z, rar) and *Compress…* (zip, 7z or tar), with progress and a button to stop. Done by `bsdtar` from libarchive, which the package depends on. Extracting never writes over anything. |
| Clipboard and drag and drop | Copy and cut use the system clipboard (GNOME's `x-special/gnome-copied-files`, URI lists and file lists), so they paste to and from other file managers. Files drag out to other apps (on Wayland; not on X11) and in from them; onto a folder, a place in the sidebar, the trash, or the empty part of the folder. A drag inside Archivador moves, with Ctrl it copies; one from another app copies. |
| Trash | The freedesktop.org home trash, so what Archivador trashes shows in every other file manager. Restore, delete, empty. A file that cannot be trashed (another drive) offers to be deleted instead. |
| Drives | Drives and volumes that are not mounted are listed in the sidebar; clicking one mounts it, asking for the passphrase of an encrypted one. |
| Applications | *Applications* is a place in the sidebar (the real one of `Aplicaciones`/`Applications`, as Nodalix's layout service records it). A folder's `.hidden` file is honoured, so the alias Nodalix keeps for the other name does not show up twice, and the icon a file or folder carries in `metadata::custom-icon` is drawn, which is how each app and the folder itself get theirs. |
| Cloud | The accounts Settings has set up (Google Drive, OneDrive, Dropbox, iCloud Drive, in `~/.config/nodalix/cloud.json`) are listed under *Cloud* in the sidebar. They are rclone remotes (`nodalix-<id>`) mounted by the user service `nodalix-cloud@<id>.service` at `~/Nube/<name>`; clicking one that is not mounted starts the service, and its eject button stops it. Archivador never writes the configuration. |
| Recent, Favorites | *Recent* lists the files the desktop remembers opening (`recently-used.xbel`), newest visit first. *Favorites* are the folders pinned with "Add to Favorites" (right click on a folder) or in the file GTK has always used, `~/.config/gtk-3.0/bookmarks`, so they are the same in every file manager. |
| Network | *Connect to a server…* mounts `smb://`, `sftp://` (`ssh://`), `ftp://`, `dav://`, `nfs://` or `afp://` addresses through GVfs, which asks for a password if it needs one; what was used is remembered in `~/.config/nodalix/archivador-servers` and listed under *Network*, along with the network places that are mounted. A server is shown only when GVfs's FUSE mount gives it a path. |
| Icons | Archivador draws its own icons, so they look the same on any icon theme: flat two-tone folders in Nodalia's teal with a glyph on the front for the user's own (Documents, Downloads, Music…), and a plain white page with a folded corner, a glyph and the extension under it for files, in one colour per kind (PDF, text, documents, sheets, slides, images, audio, video, archives, code, disk images, packages). A folder with something in it shows two sheets of paper standing in it; an empty one is empty. Right click a folder, *Customize folder…*: one of nine colours, or *Choose image…*; *Reset* undoes both. The colour is kept in the folder's `metadata::nodalix-folder-color` and the picture in `metadata::custom-icon`, which other GNOME file managers read too. |
| Thumbnails | Images are decoded by Archivador. At most four are made at a time, the ones on screen first. Videos, PDFs and everything else the system has a freedesktop.org thumbnailer for (`ffmpegthumbnailer`, Papers…, from `/usr/share/thumbnailers`) are drawn by that thumbnailer, at most two at a time, always inside a `bwrap` sandbox (system read-only, the one file read-only, one folder to write to, no home, no network); without `bwrap` they keep their icon. The pictures go to the shared `~/.cache/thumbnails` (`large`, with `Thumb::URI`/`Thumb::MTime`), so they are shared with other file managers, and a failure is noted in `fail/nodalix-archivador` so it is not retried until the file changes. Files on the network or in the cloud are not thumbnailed. The package depends on `bubblewrap` and `ffmpegthumbnailer` (video thumbnails); `papers` is optional and makes the PDF ones. |
| Dragging | A drag shows the file's icon (with a count for several). Resting it on a folder, in the list or in the sidebar, opens that folder after 0.7 s; the one it is over is outlined. Pressing on a file draws no selection box. |
| LocalSend | Right click, *Send with LocalSend…*: lists the nearby devices from the session service (`com.nodalix.LocalSend`) and sends through `/usr/lib/nodalix/localsend-send`, as the system menu always did. |
| The desktop's file manager | Archivador serves `org.freedesktop.FileManager1` (`ShowFolders`, `ShowItems`, `ShowItemProperties`) on the session bus, the interface browsers, chat apps, Steam and the OpenURI portal use for "show in folder": `ShowItems` opens the folder that holds each item, the items selected and scrolled to. The name is claimed at startup, so D-Bus can start it with `--gapplication-service` (no window until a call asks for one); with no window it quits 10 s after the last one closes. The command line is the one Nautilus took: folders, files (their folder opens with them selected) and `file://`, `trash:///` and `recent:///` URIs; `-w`/`--new-window`; `-s`/`--select <items>`; `-q`/`--quit`. A second start opens its own window; `-q` asks the service to close the windows it opened and leave. `tests/filemanager1.rs` checks all of it on a private session bus. |
| The desktop's file chooser | `nodalix-archivador --portal` is the backend of the file chooser portal, so GTK, Qt, Electron, browsers and sandboxed apps open and save files with Archivador: one or several files, a folder, save with a name (asking before replacing), the program's filters and extra choices, the last folder per program. It answers as `org.freedesktop.impl.portal.desktop.nodalix` (picked by Nodalix's `gnome-portals.conf`) and as `org.gnome.Nautilus`, which `xdg-desktop-portal-gnome` hands its choosers to: without that name a GNOME desktop with Archivador has no chooser at all. GTK 3 programs use it through `GTK_USE_PORTAL=1`, which `nodalix-gnome` sets. |
| Dialogs | *More information* (the properties, Alt+Return), *Open With…*, *Customize folder…*, the devices nearby, Preferences, the keyboard shortcuts (Ctrl+?) and About are all NDL cards drawn inside the window, as are the questions before deleting or replacing. |
| Remembers | View, sort order, reverse and hidden files, in `~/.config/nodalix/archivador.json`. |

Not done yet: the Nautilus extension API.

## Layout

| Crate | What it is |
| --- | --- |
| `crates/archivador-core` | Everything that is not drawing: reading and sorting folders, natural name order, unique names, copy / move / delete with progress, undo, searching below a folder, archives, the trash, the clipboard, the places, history, LocalSend devices and the send command, settings. No GTK; unit tested. |
| `crates/archivador` | The application: the window (`app.rs`), the list, grid and columns (`views.rs`), the sidebar (`sidebar.rs`), the cards (`sheets.rs`), a pane's folder, history and search (`pane.rs`), long jobs and undo (`ops.rs`), thumbnails, drives, mounts and other GLib services on their own thread (`giothread.rs`), clipboard and drag and drop (`platform.rs`), the file chooser (`portal.rs`, `choose.rs`) and `FileManager1` (`external.rs`). |
| `../crates/nodalix-nui` | The window, theme, dialogs and desktop services shared with the other Nodalia UI apps. |

```sh
cd apps
cargo test -p archivador-core          # no GTK needed
cargo run -p nodalix-archivador        # opens the home folder
cargo run -p nodalix-archivador -- ~/Documents
```

Strings are English in the source with a Spanish table in `i18n.rs`.

## In the system

The `nodalix-archivador` package (`packaging/nodalix-native-apps/`) replaces Nautilus: it is the
default file manager, and it keeps answering to the `nautilus` command and to
`org.gnome.Nautilus.desktop` for the programs that still ask for them by name. All of the code is
Nodalix's own; no file of Nautilus is built or shipped.
