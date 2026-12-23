//! The state of the window and what is done to the notes; `panes` draws it.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use gio::prelude::*;
use nodalix_base::Settings;
use nodalix_nui::desktop::Failed;
use nodalix_nui::dialogs::{Answer, Dialog, Dialogs};
use nodalix_nui::widgets::MenuLine;
use nodalix_nui::{accel, print, ui, Reply, Screen, Shell};
use notas_core::ink::Drawing;
use notas_core::links::{self, Target};
use notas_core::markdown;
use notas_core::store::{self, Note, Open, Saved};
use notas_core::{attach, edit, table};

use crate::editor::{self, Editor};
use crate::i18n::{tr, SECTIONS};

/// How long typing has to stop before the note is written.
pub const SAVE_AFTER: Duration = Duration::from_millis(700);
/// How long a folder has to be still before it is read again.
const RESCAN_AFTER: Duration = Duration::from_millis(500);

/// Which notes the list shows.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Shelf {
    All,
    Folder(String),
}

/// What a row of the list shows.
#[derive(Clone, PartialEq, Debug)]
pub struct Row {
    pub path: PathBuf,
    pub title: String,
    pub meta: String,
    pub pinned: bool,
}

/// What a dialog was asked for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ask {
    DeleteForGood,
    NewFolder,
    Move,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Command {
    New,
    NewFolder,
    Delete,
    Pin,
    Move,
    Choose,
    Print,
    Reveal,
    Refresh,
    Shortcuts,
    About,
    Bold,
    Italic,
    Checklist,
    Save,
    Find,
    Sidebar,
    Back,
    Picture,
    Table,
    Drawing,
    Close,
}

const KEYS: &[(&str, Command)] = &[
    ("<Control>n", Command::New),
    ("<Control><Shift>n", Command::NewFolder),
    ("<Control>f", Command::Find),
    ("<Control>s", Command::Save),
    ("<Control>p", Command::Print),
    ("<Control>d", Command::Pin),
    ("<Control>b", Command::Bold),
    ("<Control>i", Command::Italic),
    ("<Control><Shift>l", Command::Checklist),
    ("<Control>r", Command::Refresh),
    ("F5", Command::Refresh),
    ("F9", Command::Sidebar),
    ("<Alt>ArrowLeft", Command::Back),
    ("<Control>w", Command::Close),
    ("<Control>q", Command::Close),
];

type Scan = std::io::Result<(Vec<String>, Vec<Note>)>;

pub struct Notes {
    pub settings: Settings,
    pub root: PathBuf,
    pub folders: Vec<String>,
    pub notes: Vec<Note>,
    pub shelf: Shelf,
    /// The note in the editor, and its text as it is being written.
    pub open: Option<Open>,
    pub text: String,
    /// Counts the notes opened, so that each has its own editor and undo history.
    pub opened: u64,
    /// When the open note appeared, to fade it in.
    pub opened_at: f64,
    changed_at: Option<Instant>,
    rescan_at: Option<Instant>,
    pub query: String,
    pinned: Vec<String>,
    /// The list as it is shown, made again when something it depends on changes.
    pub rows: Vec<Row>,
    scanning: Option<mpsc::Receiver<(PathBuf, Scan)>>,
    scan_again: bool,
    pub scanned: bool,
    /// A file named before the folder had been read.
    waiting: Option<PathBuf>,
    pub dialogs: Dialogs<Ask>,
    pub sidebar: bool,
    pub editor: Editor,
    /// The names a link can point to, and the notes that link to the open one.
    pub names: Vec<String>,
    pub backlinks: Vec<(PathBuf, String)>,
    /// The notes left behind by following links, the latest last.
    pub history: Vec<PathBuf>,
    /// The title of the open note when it was opened: links to it are kept up if it changes.
    called: Option<String>,
    pub focus_editor: bool,
    pub focus_search: bool,
    pub show_selected: bool,
}

/// The notes folder when none has been chosen: the one there is, in either language, else one
/// named in the person's.
fn default_root() -> PathBuf {
    let documents = glib::user_special_dir(glib::UserDirectory::Documents)
        .filter(|d| *d != glib::home_dir())
        .unwrap_or_else(|| glib::home_dir().join("Documents"));
    let (first, second) = if nodalix_base::spanish() {
        ("Notas", "Notes")
    } else {
        ("Notes", "Notas")
    };
    let other = documents.join(second);
    if !documents.join(first).is_dir() && other.is_dir() {
        other
    } else {
        documents.join(first)
    }
}

/// The day and the time a note was last changed, here.
fn local(note: &Note) -> Option<(String, String)> {
    let seconds = note
        .modified
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
    let then = glib::DateTime::from_unix_local(seconds).ok()?;
    let date = nodalix_base::dates::short_date((then.year(), then.month(), then.day_of_month()));
    Some((date, format!("{:02}:{:02}", then.hour(), then.minute())))
}

/// Today's notes show their time, older ones their date.
fn when(note: &Note) -> String {
    let Some((date, time)) = local(note) else {
        return String::new();
    };
    let today = glib::DateTime::now_local()
        .ok()
        .map(|now| nodalix_base::dates::short_date((now.year(), now.month(), now.day_of_month())));
    if today.as_deref() == Some(date.as_str()) {
        time
    } else {
        date
    }
}

impl Notes {
    pub fn new(shell: &mut Shell) -> Self {
        let settings = Settings::open("notes");
        let root = settings
            .text("folder")
            .map_or_else(default_root, PathBuf::from);
        let mut this = Self::with(settings, root);
        this.scan(shell);
        this
    }

    /// The window on the folder `root`, not read yet.
    pub fn with(settings: Settings, root: PathBuf) -> Self {
        Self {
            pinned: settings.list("pinned"),
            sidebar: settings.flag("sidebar", true),
            settings,
            root,
            folders: Vec::new(),
            notes: Vec::new(),
            shelf: Shelf::All,
            open: None,
            text: String::new(),
            opened: 0,
            opened_at: 0.0,
            changed_at: None,
            rescan_at: None,
            query: String::new(),
            rows: Vec::new(),
            scanning: None,
            scan_again: false,
            scanned: false,
            waiting: None,
            dialogs: Dialogs::default(),
            editor: Editor::default(),
            names: Vec::new(),
            backlinks: Vec::new(),
            history: Vec::new(),
            called: None,
            focus_editor: false,
            focus_search: false,
            show_selected: false,
        }
    }

    pub fn editor_id(&self) -> ui::Id {
        ui::Id::unique(("note", self.opened))
    }

    // ----- reading --------------------------------------------------------------------------

    /// Reads the folder off the window's thread.
    pub fn scan(&mut self, shell: &mut Shell) {
        if self.scanning.is_some() {
            self.scan_again = true;
            return;
        }
        let (send, receive) = mpsc::channel();
        let root = self.root.clone();
        let ctx = shell.ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("scan".into())
            .spawn(move || {
                let result = std::fs::create_dir_all(&root).and_then(|()| store::scan(&root));
                if send.send((root, result)).is_ok() {
                    ctx.request_repaint();
                }
            });
        match spawned {
            Ok(_) => self.scanning = Some(receive),
            Err(error) => self
                .dialogs
                .notice(tr("Can't read the notes folder"), error.to_string()),
        }
    }

    fn receive_scan(&mut self, shell: &mut Shell) {
        let Some(receiver) = &self.scanning else {
            return;
        };
        let (root, result) = match receiver.try_recv() {
            Ok(answer) => answer,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.scanning = None;
                return;
            }
        };
        self.scanning = None;
        let again = std::mem::take(&mut self.scan_again) || root != self.root;
        if root == self.root {
            match result {
                Ok((folders, notes)) => self.scanned(shell, folders, notes),
                Err(error) => self.dialogs.notice(
                    tr("Can't read the notes folder"),
                    format!("{}\n{error}", root.display()),
                ),
            }
        }
        if again {
            self.scan(shell);
        }
    }

    fn scanned(&mut self, shell: &mut Shell, folders: Vec<String>, notes: Vec<Note>) {
        let rewatch = folders != self.folders || !self.scanned;
        self.folders = folders;
        self.notes = notes;
        if rewatch {
            let watched = std::iter::once(self.root.clone())
                .chain(self.folders.iter().map(|f| self.root.join(f)))
                .collect();
            shell.desktop.watch(watched);
        }
        if let Shelf::Folder(folder) = &self.shelf {
            if !self.folders.contains(folder) {
                self.shelf = Shelf::All;
            }
        }
        self.reload_if_changed(shell);
        self.refresh_rows();
        self.refresh_links();
        if !std::mem::replace(&mut self.scanned, true) {
            let first = self
                .waiting
                .take()
                .or_else(|| self.rows.first().map(|r| r.path.clone()));
            if let Some(path) = first {
                self.edit(shell, &path);
            }
        }
    }

    /// A note that changed on disk and has nothing unsaved here is read again.
    fn reload_if_changed(&mut self, shell: &mut Shell) {
        let Some(open) = &self.open else { return };
        if self.text != open.saved {
            return;
        }
        match Open::read(open.path.clone()) {
            Ok(fresh) if fresh.saved != open.saved => self.install(shell, fresh),
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => self.close_note(),
            Err(_) => {}
        }
    }

    // ----- showing --------------------------------------------------------------------------

    pub fn relative(&self, path: &Path) -> String {
        path.strip_prefix(&self.root)
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned()
    }

    /// Makes the list again: the shelf's notes that match, pinned ones first, newest first.
    pub fn refresh_rows(&mut self) {
        let mut shown: Vec<(bool, &Note)> = self
            .notes
            .iter()
            .filter(|n| match &self.shelf {
                Shelf::All => true,
                Shelf::Folder(folder) => n.folder == *folder,
            })
            .filter(|n| n.matches(&self.query))
            .map(|n| (self.pinned.contains(&self.relative(&n.path)), n))
            .collect();
        shown.sort_by_key(|(pinned, _)| !*pinned);
        self.rows = shown
            .into_iter()
            .map(|(pinned, note)| {
                let mut meta = when(note);
                if !note.snippet.is_empty() {
                    meta = format!("{meta}  {}", note.snippet);
                }
                Row {
                    path: note.path.clone(),
                    title: note.title.clone(),
                    meta,
                    pinned,
                }
            })
            .collect();
    }

    /// Works out what links can point to, and what points to the open note.
    fn refresh_links(&mut self) {
        let open = self.open.as_ref().map(|o| o.path.clone());
        let current = self.notes.iter().find(|n| Some(&n.path) == open.as_ref());
        self.names = self
            .notes
            .iter()
            .filter(|n| Some(&n.path) != open.as_ref())
            .map(|n| n.title.clone())
            .collect();
        self.backlinks = current.map_or_else(Vec::new, |current| {
            self.notes
                .iter()
                .filter(|n| n.path != current.path)
                .filter(|n| n.links.iter().any(|name| links::names_note(name, current)))
                .map(|n| (n.path.clone(), n.title.clone()))
                .collect()
        });
    }

    /// Opens a note chosen in the list: the trail of followed links ends there.
    pub fn choose(&mut self, shell: &mut Shell, path: &Path) {
        self.history.clear();
        self.edit(shell, path);
    }

    /// Opens `path`, remembering where one was.
    pub fn go(&mut self, shell: &mut Shell, path: &Path) {
        let from = self.open.as_ref().map(|o| o.path.clone());
        self.edit(shell, path);
        if let Some(from) = from {
            if self.open.as_ref().is_some_and(|o| o.path != from) {
                self.history.push(from);
            }
        }
    }

    pub fn back(&mut self, shell: &mut Shell) {
        while let Some(path) = self.history.pop() {
            if path.is_file() {
                self.edit(shell, &path);
                return;
            }
        }
    }

    /// Goes where a link says. A note that is not there yet is made.
    pub fn follow(&mut self, shell: &mut Shell, target: &Target) {
        let name = match target {
            Target::Web(address) => {
                shell.desktop.open_uri(address);
                return;
            }
            Target::Note(name) => name,
        };
        self.flush();
        let folder = self
            .open
            .as_ref()
            .and_then(|o| self.notes.iter().find(|n| n.path == o.path))
            .map_or_else(String::new, |n| n.folder.clone());
        if let Some(note) = links::resolve(&self.notes, name, &folder) {
            let path = note.path.clone();
            self.go(shell, &path);
            return;
        }
        let dir = self
            .open
            .as_ref()
            .and_then(|o| o.path.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| self.shelf_dir());
        let made = Open::create(&dir, name).and_then(|mut open| {
            open.save(name, tr("conflict"))?;
            Ok(open)
        });
        match made {
            Ok(open) => {
                self.go(shell, &open.path);
                self.focus_editor = true;
                self.scan(shell);
            }
            Err(error) => self
                .dialogs
                .notice(tr("Can't save the note"), error.to_string()),
        }
    }

    /// Points the links that named the open note at its new title.
    fn keep_links(&mut self, shell: &mut Shell) {
        let Some(old) = self.called.take() else {
            return;
        };
        let Some(open) = &self.open else { return };
        let Some(new) = store::title_of(&self.text) else {
            return;
        };
        let path = open.path.clone();
        // A name that another note also answers to still leads somewhere: it is left alone.
        if links::same(&old, &new)
            || self
                .notes
                .iter()
                .any(|n| n.path != path && links::names_note(&old, n))
        {
            return;
        }
        let linking: Vec<PathBuf> = self
            .notes
            .iter()
            .filter(|n| n.path != path && n.links.iter().any(|l| links::same(l, &old)))
            .map(|n| n.path.clone())
            .collect();
        if linking.is_empty() {
            return;
        }
        for other in linking {
            let kept = Open::read(other.clone()).and_then(|mut open| {
                match links::retarget(&open.saved, &old, &new) {
                    Some(text) => open.save(&text, tr("conflict")).map(|_| ()),
                    None => Ok(()),
                }
            });
            if let Err(error) = kept {
                self.dialogs.notice(
                    tr("Can't update a link"),
                    format!("{}\n{error}", other.display()),
                );
            }
        }
        self.scan(shell);
    }

    /// When the open note was last changed, as its first line says.
    pub fn stamp(&self) -> Option<String> {
        let open = self.open.as_ref()?;
        let note = self.notes.iter().find(|n| n.path == open.path)?;
        let (date, time) = local(note)?;
        Some(format!("{date}, {time}"))
    }

    /// The open note's file name and folder.
    pub fn heading(&self) -> Option<(String, String)> {
        let open = self.open.as_ref()?;
        let name = open
            .path
            .file_stem()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        let folder = open
            .path
            .parent()
            .filter(|p| **p != self.root)
            .and_then(Path::file_name)
            .map_or_else(String::new, |f| f.to_string_lossy().into_owned());
        Some((name, folder))
    }

    // ----- writing --------------------------------------------------------------------------

    /// What is typed is written once the typing stops.
    pub fn edited(&mut self) {
        self.changed_at = Some(Instant::now());
    }

    fn save_when_due(&mut self, ctx: &ui::Context) {
        let Some(changed) = self.changed_at else {
            return;
        };
        match SAVE_AFTER.checked_sub(changed.elapsed()) {
            Some(left) => ctx.request_repaint_after(left),
            None => self.flush(),
        }
    }

    /// Writes what is in the editor, if it changed.
    pub fn flush(&mut self) {
        self.changed_at = None;
        let Some(open) = self.open.as_mut() else {
            return;
        };
        if open.saved == self.text {
            return;
        }
        let before = open.path.clone();
        let result = open.save(&self.text, tr("conflict"));
        let after = open.path.clone();
        match result {
            Ok(saved) => {
                if before != after && saved == Saved::Written {
                    self.repin(&before, Some(&after));
                }
                if saved != Saved::Written {
                    self.dialogs.notice(
                        tr("The note was also changed elsewhere"),
                        tr("That version stays as it was. Yours is now in a copy next to it."),
                    );
                }
                // The list shows the new title without waiting for the folder to be read.
                if let Some(note) = self.notes.iter_mut().find(|n| n.path == before) {
                    note.path = after;
                    if let Some(title) = store::title_of(&self.text) {
                        note.title = title;
                    }
                }
                self.refresh_rows();
            }
            Err(error) => self.dialogs.notice(
                tr("Can't save the note"),
                format!("{}\n{error}", after.display()),
            ),
        }
    }

    /// Before leaving the open note: save it, or drop it if nothing was ever written in it.
    /// `false` when it could not be saved, and must stay.
    pub fn leave(&mut self, shell: &mut Shell) -> bool {
        self.flush();
        let Some(open) = &self.open else {
            return true;
        };
        if open.saved != self.text {
            return false;
        }
        if self.text.is_empty() && std::fs::metadata(&open.path).is_ok_and(|m| m.len() == 0) {
            // An empty file holds nothing to lose.
            if std::fs::remove_file(&open.path).is_ok() {
                let path = open.path.clone();
                self.notes.retain(|n| n.path != path);
                self.open = None;
                self.refresh_rows();
            }
        }
        self.keep_links(shell);
        true
    }

    fn install(&mut self, shell: &mut Shell, open: Open) {
        self.text.clone_from(&open.saved);
        self.open = Some(open);
        self.changed_at = None;
        self.opened += 1;
        self.editor.pictures.clear();
        self.editor.board.forget();
        self.called = store::title_of(&self.text);
        self.opened_at = shell.ctx.input(|i| i.time);
        editor::forget(
            &shell.ctx,
            ui::Id::unique(("note", self.opened.wrapping_sub(1))),
        );
        self.refresh_links();
    }

    fn close_note(&mut self) {
        self.open = None;
        self.called = None;
        self.backlinks.clear();
        self.text.clear();
        self.changed_at = None;
    }

    pub fn edit(&mut self, shell: &mut Shell, path: &Path) {
        if self.open.as_ref().is_some_and(|o| o.path == path) {
            return;
        }
        if !self.leave(shell) {
            return;
        }
        match Open::read(path.to_path_buf()) {
            Ok(open) => {
                self.install(shell, open);
                self.show_selected = true;
            }
            Err(error) => {
                self.close_note();
                self.dialogs.notice(
                    tr("Can't open this note"),
                    format!("{}\n{error}", path.display()),
                );
            }
        }
    }

    fn shelf_dir(&self) -> PathBuf {
        match &self.shelf {
            Shelf::All => self.root.clone(),
            Shelf::Folder(folder) => self.root.join(folder),
        }
    }

    pub fn new_note(&mut self, shell: &mut Shell) {
        if !self.leave(shell) {
            return;
        }
        match Open::create(&self.shelf_dir(), tr("New note")) {
            Ok(open) => {
                self.query.clear();
                self.install(shell, open);
                self.focus_editor = true;
                self.show_selected = true;
                self.scan(shell);
            }
            Err(error) => self
                .dialogs
                .notice(tr("Can't save the note"), error.to_string()),
        }
    }

    /// Keeps the pin of a note that changed its path, or drops it.
    fn repin(&mut self, before: &Path, after: Option<&Path>) {
        let before = self.relative(before);
        if let Some(at) = self.pinned.iter().position(|p| *p == before) {
            match after {
                Some(after) => self.pinned[at] = self.relative(after),
                None => {
                    self.pinned.remove(at);
                }
            }
            self.settings.set_list("pinned", &self.pinned);
        }
    }

    pub fn pin(&mut self) {
        self.flush();
        let Some(path) = self.open.as_ref().map(|o| o.path.clone()) else {
            return;
        };
        let relative = self.relative(&path);
        match self.pinned.iter().position(|p| *p == relative) {
            Some(at) => {
                self.pinned.remove(at);
            }
            None => self.pinned.push(relative),
        }
        self.settings.set_list("pinned", &self.pinned);
        self.refresh_rows();
        self.show_selected = true;
    }

    pub fn delete(&mut self, shell: &mut Shell) {
        self.flush();
        let Some(path) = self.open.as_ref().map(|o| o.path.clone()) else {
            return;
        };
        match gio::File::for_path(&path).trash(gio::Cancellable::NONE) {
            Ok(()) => self.forget(shell, &path),
            // Some cloud folders have no trash: ask before deleting for good.
            Err(_) => self.dialogs.present(Dialog::Confirm {
                heading: tr("Delete this note for good?").into(),
                body: tr("This folder has no trash, so it cannot be brought back.").into(),
                accept: tr("Delete").into(),
                ask: Ask::DeleteForGood,
            }),
        }
    }

    fn forget(&mut self, shell: &mut Shell, path: &Path) {
        self.repin(path, None);
        self.notes.retain(|n| n.path != path);
        if self.open.as_ref().is_some_and(|o| o.path == path) {
            self.close_note();
        }
        self.refresh_rows();
        self.scan(shell);
    }

    pub fn move_to(&mut self, shell: &mut Shell, dir: &Path) {
        self.flush();
        let Some(path) = self.open.as_ref().map(|o| o.path.clone()) else {
            return;
        };
        if path.parent() == Some(dir) {
            return;
        }
        let name = path
            .file_stem()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        let to = store::free_path(dir, &name);
        // Its pictures go first: a note that moves keeps showing them.
        let from = path.parent().map_or_else(PathBuf::new, Path::to_path_buf);
        if let Err(error) = attach::carry(&self.text, &from, dir) {
            self.dialogs
                .notice(tr("Can't move the note"), error.to_string());
            return;
        }
        match std::fs::rename(&path, &to) {
            Ok(()) => {
                self.repin(&path, Some(&to));
                if let Some(open) = self.open.as_mut() {
                    open.path = to;
                }
                self.scan(shell);
            }
            Err(error) => self
                .dialogs
                .notice(tr("Can't move the note"), error.to_string()),
        }
    }

    /// The folder the open note is in.
    pub fn note_dir(&self) -> PathBuf {
        self.open
            .as_ref()
            .and_then(|o| o.path.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| self.shelf_dir())
    }

    /// Writes `markdown` on a line of its own where the cursor is.
    fn insert(&mut self, ctx: &ui::Context, markdown: &str) {
        let id = self.editor_id();
        let cursor = editor::cursor(ctx, id).unwrap_or_else(|| self.text.chars().count());
        let (text, after) = edit::insert_block(&self.text, cursor, markdown);
        self.text = text;
        editor::place(ctx, id, after);
        self.focus_editor = true;
        self.edited();
    }

    /// Keeps a picture beside the open note and shows it at the cursor; says where.
    fn keep_picture(&mut self, ctx: &ui::Context, name: &str, bytes: &[u8]) -> Option<PathBuf> {
        let folder = if nodalix_base::spanish() {
            attach::FOLDERS[0]
        } else {
            attach::FOLDERS[1]
        };
        let dir = self.note_dir();
        match attach::keep(&dir, folder, name, bytes) {
            Ok(markdown) => {
                self.insert(ctx, &markdown);
                attach::file(&dir, attach::picture(&markdown)?)
            }
            Err(error) => {
                self.dialogs
                    .notice(tr("Can't add the picture"), error.to_string());
                None
            }
        }
    }

    /// Puts an empty drawing at the cursor and starts drawing on it.
    fn add_drawing(&mut self, ctx: &ui::Context) {
        let name = glib::DateTime::now_local()
            .and_then(|now| now.format("%Y-%m-%d-%H%M%S"))
            .map_or_else(
                |_| format!("{}.svg", tr("drawing")),
                |stamp| format!("{}-{stamp}.svg", tr("drawing")),
            );
        let blank = Drawing::default().to_svg();
        if let Some(file) = self.keep_picture(ctx, &name, blank.as_bytes()) {
            // It is there to be drawn on, so the keyboard leaves the text.
            self.focus_editor = false;
            let id = self.editor_id();
            ctx.memory_mut(|m| m.surrender_focus(id));
            self.editor.board.start(&file);
        }
    }

    /// Takes a picture pasted from the clipboard.
    pub fn paste_picture(&mut self, ctx: &ui::Context, image: &ui::ColorImage) {
        match crate::pictures::png(image) {
            Ok(bytes) => {
                let name = glib::DateTime::now_local()
                    .and_then(|now| now.format("%Y-%m-%d-%H%M%S.png"))
                    .map_or_else(|_| "imagen.png".to_string(), |s| s.to_string());
                self.keep_picture(ctx, &name, &bytes);
            }
            Err(error) => self
                .dialogs
                .notice(tr("Can't add the picture"), error.to_string()),
        }
    }

    /// Copies pictures dropped on the window, or chosen, into the open note.
    pub fn add_pictures(&mut self, shell: &mut Shell, files: &[PathBuf]) {
        if self.open.is_none() {
            return;
        }
        for file in files.iter().filter(|f| attach::is_picture(f)) {
            let name = file
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            match std::fs::read(file) {
                Ok(bytes) => {
                    self.keep_picture(&shell.ctx, &name, &bytes);
                }
                Err(error) => self.dialogs.notice(
                    tr("Can't add the picture"),
                    format!("{}\n{error}", file.display()),
                ),
            }
        }
    }

    fn set_root(&mut self, shell: &mut Shell, path: PathBuf) {
        if !self.leave(shell) {
            return;
        }
        self.close_note();
        if let Some(text) = path.to_str() {
            self.settings.set_text("folder", text);
        }
        self.root = path;
        self.shelf = Shelf::All;
        self.notes.clear();
        self.folders.clear();
        self.refresh_rows();
        self.scanned = false;
        self.scan(shell);
    }

    fn print(&mut self, shell: &mut Shell) {
        let Some((title, _)) = self.heading() else {
            return;
        };
        match print::text_to_pdf(&markdown::printed(&self.text)) {
            Ok(file) => shell.desktop.print(&title, file),
            Err(error) => self.dialogs.notice(tr("Can't print"), error),
        }
    }

    // ----- commands -------------------------------------------------------------------------

    pub fn run(&mut self, shell: &mut Shell, ui: &ui::Ui, command: Command) {
        match command {
            Command::New => self.new_note(shell),
            Command::Delete => self.delete(shell),
            Command::Pin => self.pin(),
            Command::Save => self.flush(),
            Command::Find => self.focus_search = true,
            Command::Refresh => self.scan(shell),
            Command::Back => self.back(shell),
            Command::Table => {
                if self.open.is_some() {
                    let headings = [tr("Column 1"), tr("Column 2")];
                    let ctx = shell.ctx.clone();
                    let new = table::new(&headings);
                    self.insert(&ctx, &new);
                    // The first heading is left selected, to be typed over.
                    let id = self.editor_id();
                    if let Some(after) = editor::cursor(&ctx, id) {
                        let start = after.saturating_sub(new.chars().count() + 1) + 2;
                        editor::mark(&ctx, id, start, start + headings[0].chars().count());
                        // A field without the keyboard forgets what is selected in it.
                        ctx.memory_mut(|m| m.request_focus(id));
                    }
                }
            }
            Command::Drawing => {
                if self.open.is_some() {
                    let ctx = shell.ctx.clone();
                    self.add_drawing(&ctx);
                }
            }
            Command::Picture => {
                if self.open.is_some() {
                    shell.desktop.choose_files(
                        tr("Insert a picture…"),
                        tr("Pictures"),
                        &["image/png", "image/jpeg", "image/gif", "image/webp"],
                    );
                }
            }
            Command::Sidebar => {
                self.sidebar = !self.sidebar;
                self.settings.set_flag("sidebar", self.sidebar);
            }
            Command::Close => ui.ctx().send_viewport_cmd(ui::ViewportCommand::Close),
            Command::Bold | Command::Italic | Command::Checklist => {
                if self.open.is_some() {
                    let change = match command {
                        Command::Bold => editor::Command::Bold,
                        Command::Italic => editor::Command::Italic,
                        _ => editor::Command::Checklist,
                    };
                    editor::apply(ui, self.editor_id(), &mut self.text, change);
                    self.edited();
                }
            }
            Command::NewFolder => self.dialogs.present(Dialog::Text {
                heading: tr("New folder").into(),
                text: String::new(),
                accept: tr("Create").into(),
                ask: Ask::NewFolder,
            }),
            Command::Move => {
                if self.open.is_some() {
                    let mut choices = vec![tr("No folder").to_string()];
                    choices.extend(self.folders.iter().cloned());
                    self.dialogs.present(Dialog::Choose {
                        heading: tr("Move to…").into(),
                        choices,
                        chosen: 0,
                        accept: tr("Move").into(),
                        ask: Ask::Move,
                    });
                }
            }
            Command::Choose => shell
                .desktop
                .choose_folder(tr("Choose the notes folder…"), &self.root),
            Command::Print => self.print(shell),
            Command::Reveal => {
                let path = self.open.as_ref().map_or(&self.root, |o| &o.path);
                shell.desktop.reveal(path);
            }
            Command::Shortcuts => self.dialogs.present(Dialog::Shortcuts(SECTIONS)),
            Command::About => self.dialogs.present(Dialog::About {
                name: tr("Notes").into(),
                comments: tr("Notes as plain Markdown files, for Nodalix.").into(),
                version: env!("CARGO_PKG_VERSION"),
                icon: "note",
            }),
        }
    }

    pub fn answer(&mut self, shell: &mut Shell, answer: Answer<Ask>) {
        match answer {
            Answer::Yes(Ask::DeleteForGood) => {
                let Some(path) = self.open.as_ref().map(|o| o.path.clone()) else {
                    return;
                };
                match std::fs::remove_file(&path) {
                    Ok(()) => self.forget(shell, &path),
                    Err(error) => self
                        .dialogs
                        .notice(tr("Can't delete the note"), error.to_string()),
                }
            }
            Answer::Text(Ask::NewFolder, name) => match store::create_folder(&self.root, &name) {
                Ok(path) => {
                    if let Some(folder) = path.file_name() {
                        self.shelf = Shelf::Folder(folder.to_string_lossy().into_owned());
                    }
                    self.scan(shell);
                }
                Err(error) => self
                    .dialogs
                    .notice(tr("Can't create the folder"), error.to_string()),
            },
            Answer::Chosen(Ask::Move, at) => {
                let dir = at
                    .checked_sub(1)
                    .and_then(|i| self.folders.get(i))
                    .map_or_else(|| self.root.clone(), |f| self.root.join(f));
                self.move_to(shell, &dir);
            }
            _ => {}
        }
    }

    /// The header's menu.
    pub fn menu(&self) -> Vec<Vec<MenuLine<'static, Command>>> {
        let spanish = nodalix_base::spanish();
        let line = |icon, label: &'static str, keys: &str, action| MenuLine {
            icon,
            label,
            shortcut: accel::label(keys, spanish),
            action,
        };
        vec![
            vec![
                line("pin", tr("Pin or unpin"), "<Control>d", Command::Pin),
                line(
                    "check-square",
                    tr("Checklist"),
                    "<Control><Shift>l",
                    Command::Checklist,
                ),
                line("image", tr("Insert a picture…"), "", Command::Picture),
                line("grid", tr("Insert a table"), "", Command::Table),
                line("pen", tr("Add a drawing"), "", Command::Drawing),
                line("folder", tr("Move to…"), "", Command::Move),
            ],
            vec![
                line(
                    "folder-plus",
                    tr("New folder"),
                    "<Control><Shift>n",
                    Command::NewFolder,
                ),
                line("drive", tr("Choose the notes folder…"), "", Command::Choose),
                line("print", tr("Print…"), "<Control>p", Command::Print),
                line("external-link", tr("Show in folder"), "", Command::Reveal),
                line("refresh", tr("Refresh"), "<Control>r", Command::Refresh),
            ],
            vec![
                line("keyboard", tr("Keyboard shortcuts"), "", Command::Shortcuts),
                line("info", tr("About"), "", Command::About),
            ],
        ]
    }

    /// What has to happen before drawing: the keys, the folder read, the save that is due.
    fn step(&mut self, shell: &mut Shell, ui: &ui::Ui) {
        self.receive_scan(shell);
        if let Some(at) = self.rescan_at {
            match at.checked_duration_since(Instant::now()) {
                Some(left) => ui.ctx().request_repaint_after(left),
                None => {
                    self.rescan_at = None;
                    self.scan(shell);
                }
            }
        }
        let dropped: Vec<PathBuf> = ui.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        if !dropped.is_empty() && !self.dialogs.is_open() {
            self.add_pictures(shell, &dropped);
        }
        if !self.dialogs.is_open() {
            if let Some(command) = accel::first(ui.ctx(), KEYS) {
                self.run(shell, ui, command);
            }
        }
        // Leaving the window writes what is pending.
        if ui.input(|i| !i.focused) && self.changed_at.is_some() {
            self.flush();
        }
        self.save_when_due(ui.ctx());
    }
}

impl Screen for Notes {
    fn ui(&mut self, ui: &mut ui::Ui, shell: &mut Shell) {
        self.step(shell, ui);
        self.draw(ui, shell);
        if let Some(answer) = self.dialogs.show(ui.ctx(), &shell.look, tr) {
            self.answer(shell, answer);
            ui.ctx().request_repaint();
        }
    }

    fn open(&mut self, arguments: &[String], shell: &mut Shell) {
        let Some(path) = arguments
            .first()
            .and_then(|a| gio::File::for_commandline_arg(a).path())
        else {
            return;
        };
        if self.scanned {
            self.edit(shell, &path);
        } else {
            self.waiting = Some(path);
        }
    }

    fn reply(&mut self, reply: Reply, shell: &mut Shell) {
        match reply {
            Reply::Folder(Some(path)) => self.set_root(shell, path),
            Reply::Folder(None) => {}
            Reply::Files(files) => self.add_pictures(shell, &files),
            Reply::Changed => {
                self.rescan_at = Some(Instant::now() + RESCAN_AFTER);
                shell.ctx.request_repaint();
            }
            Reply::Failed(what, error) => {
                let heading = match what {
                    Failed::Choose => tr("Can't choose a folder"),
                    Failed::Print => tr("Can't print"),
                    Failed::Reveal => tr("Show in folder"),
                    Failed::Open => tr("Can't open this address"),
                };
                self.dialogs.notice(heading, error);
            }
        }
    }

    fn close(&mut self, shell: &mut Shell) -> bool {
        self.leave(shell)
    }

    fn title(&self) -> String {
        self.heading()
            .map_or_else(|| tr("Notes").to_string(), |(name, _)| name)
    }
}
