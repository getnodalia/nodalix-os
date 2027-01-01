//! The windows: tabs with one file each, the find bar, the status line and everything asked of
//! a file.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::SystemTime;

use editor_core::buffer::Buffer;
use editor_core::highlight::{self, Colouring};
use editor_core::{tabs, LineEnding, LoadError, Loaded};
use nodalix_base::Settings;
use nodalix_nui::dialogs::{Dialog, Dialogs};
use nodalix_nui::ui::{self, Ui, ViewportCommand, ViewportId};
use nodalix_nui::{appmenu, print, Reply, Screen, Shell};

use crate::i18n::{tr, SECTIONS};
use nodalix_code::View;

mod draw;

/// Above this much text the highlighter is left off: it would make typing sluggish.
const HIGHLIGHT_LIMIT: usize = 5 * 1024 * 1024;
/// The font sizes zoom steps through, in points.
pub const SIZES: [f32; 13] = [
    8.0, 9.0, 10.0, 11.0, 12.0, 13.0, 14.0, 16.0, 18.0, 20.0, 24.0, 28.0, 32.0,
];
pub const DEFAULT_SIZE: usize = 5;
const TABS: f32 = 36.0;
const STATUS: f32 = 26.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Command {
    NewTab,
    CloseTab,
    ReopenTab,
    NextTab,
    PreviousTab,
    Tab(usize),
    Open,
    Save,
    SaveAs,
    Print,
    NewWindow,
    Find,
    Replace,
    FindNext,
    FindPrevious,
    GoToLine,
    Palette,
    Language,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Wrap,
    LineNumbers,
    Restore,
    Shortcuts,
    About,
    Quit,
}

const KEYS: &[(&str, Command)] = &[
    ("<Control>t", Command::NewTab),
    ("<Control>w", Command::CloseTab),
    ("<Control><Shift>t", Command::ReopenTab),
    ("<Control>PageDown", Command::NextTab),
    ("<Control>Tab", Command::NextTab),
    ("<Control>PageUp", Command::PreviousTab),
    ("<Control><Shift>Tab", Command::PreviousTab),
    ("<Alt>1", Command::Tab(0)),
    ("<Alt>2", Command::Tab(1)),
    ("<Alt>3", Command::Tab(2)),
    ("<Alt>4", Command::Tab(3)),
    ("<Alt>5", Command::Tab(4)),
    ("<Alt>6", Command::Tab(5)),
    ("<Alt>7", Command::Tab(6)),
    ("<Alt>8", Command::Tab(7)),
    ("<Alt>9", Command::Tab(8)),
    ("<Control>o", Command::Open),
    ("<Control><Shift>s", Command::SaveAs),
    ("<Control>s", Command::Save),
    ("<Control>p", Command::Print),
    ("<Control>n", Command::NewWindow),
    ("<Control>f", Command::Find),
    ("<Control>h", Command::Replace),
    ("<Control><Shift>g", Command::FindPrevious),
    ("<Control>g", Command::FindNext),
    ("<Control>l", Command::GoToLine),
    ("<Control><Shift>p", Command::Palette),
    ("<Control>Plus", Command::ZoomIn),
    ("<Control>Equals", Command::ZoomIn),
    ("<Control>Minus", Command::ZoomOut),
    ("<Control>0", Command::ZoomReset),
    ("<Control>q", Command::Quit),
];

/// The command palette's list.
pub const COMMANDS: &[(&str, Command)] = &[
    ("New tab", Command::NewTab),
    ("New window", Command::NewWindow),
    ("Open…", Command::Open),
    ("Save", Command::Save),
    ("Save as…", Command::SaveAs),
    ("Print…", Command::Print),
    ("Close tab", Command::CloseTab),
    ("Reopen closed tab", Command::ReopenTab),
    ("Next tab", Command::NextTab),
    ("Previous tab", Command::PreviousTab),
    ("Find", Command::Find),
    ("Find and replace", Command::Replace),
    ("Next match", Command::FindNext),
    ("Previous match", Command::FindPrevious),
    ("Go to line", Command::GoToLine),
    ("Language…", Command::Language),
    ("Wrap lines", Command::Wrap),
    ("Line numbers", Command::LineNumbers),
    ("Reopen files on start", Command::Restore),
    ("Zoom in", Command::ZoomIn),
    ("Zoom out", Command::ZoomOut),
    ("Actual size", Command::ZoomReset),
    ("Keyboard shortcuts", Command::Shortcuts),
    ("About", Command::About),
    ("Quit", Command::Quit),
];

/// Work done away from the window, so that a slow disk never freezes it.
pub type Spawn = Box<dyn Fn(Box<dyn FnOnce() + Send>)>;

/// What to do once a file has been saved, or given up on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum After {
    Nothing,
    CloseTab,
    CloseWindow,
}

enum Saved {
    /// Someone else changed the file since it was read.
    Conflict,
    Done(Option<SystemTime>),
    Failed(String),
}

/// What a thread came back with.
pub enum Done {
    Loaded {
        doc: u64,
        path: PathBuf,
        line: Option<u32>,
        result: Result<Loaded, LoadError>,
    },
    Saved {
        doc: u64,
        path: PathBuf,
        state: u64,
        after: After,
        outcome: Outcome,
    },
}

pub struct Outcome(Saved);

/// The find bar of a document.
#[derive(Default)]
pub struct Find {
    pub query: String,
    pub replacement: String,
    pub replacing: bool,
    pub match_case: bool,
    pub matches: Vec<Range<usize>>,
    /// What `matches` were found for.
    found_for: Option<(String, bool, u64)>,
    focus: bool,
}

pub struct Doc {
    pub id: u64,
    pub path: Option<PathBuf>,
    ending: LineEnding,
    bom: bool,
    /// When the file was last read or written here.
    modified: Option<SystemTime>,
    /// Which empty file this is: 1 for "Untitled", 2 for "Untitled 2"…
    number: usize,
    pub buffer: Buffer,
    view: View,
    colouring: Option<Colouring>,
    pub language: Option<&'static str>,
    loading: bool,
    saving: bool,
    pub find: Option<Find>,
}

impl Doc {
    fn new(id: u64, number: usize) -> Self {
        Self {
            id,
            path: None,
            ending: LineEnding::Lf,
            bom: false,
            modified: None,
            number,
            buffer: Buffer::new(""),
            view: View::default(),
            colouring: None,
            language: None,
            loading: false,
            saving: false,
            find: None,
        }
    }

    /// A tab nothing has been done to: a file can take its place.
    fn pristine(&self) -> bool {
        self.path.is_none() && !self.loading && !self.buffer.modified() && self.buffer.is_empty()
    }

    pub fn name(&self) -> String {
        match &self.path {
            Some(path) => path.file_name().map_or_else(
                || path.to_string_lossy().into_owned(),
                |n| n.to_string_lossy().into_owned(),
            ),
            None if self.number <= 1 => tr("Untitled").to_string(),
            None => format!("{} {}", tr("Untitled"), self.number),
        }
    }

    /// The name, with a mark while there are changes to save.
    pub fn shown_name(&self) -> String {
        let name = self.name();
        if self.buffer.modified() {
            format!("● {name}")
        } else {
            name
        }
    }

    fn folder(&self) -> Option<PathBuf> {
        self.path.as_deref().and_then(Path::parent).map(Into::into)
    }

    fn set_language(&mut self, language: Option<&'static str>) {
        self.language = language;
        self.colouring = None;
    }

    fn guess_language(&mut self) {
        let language = self
            .path
            .as_deref()
            .and_then(|p| highlight::language_of(p, &self.buffer.line(0)));
        self.set_language(language);
    }

    /// Moves to the match after (or before) the selection, going round at the ends.
    /// `from_start` looks from where the selection begins, so that typing more of a word keeps
    /// the same match.
    fn step(&mut self, forward: bool, from_start: bool) {
        self.search();
        let Some(find) = &self.find else { return };
        let chosen = self.buffer.selection().range();
        let next = if forward {
            let from = if from_start { chosen.start } else { chosen.end };
            find.matches
                .iter()
                .find(|m| m.start >= from)
                .or_else(|| find.matches.first())
        } else {
            find.matches
                .iter()
                .rev()
                .find(|m| m.end <= chosen.start)
                .or_else(|| find.matches.last())
        };
        if let Some(found) = next.cloned() {
            self.buffer.select(found.start, found.end);
            self.view.reveal = true;
        }
    }

    /// Finds again when the words, the case or the text changed.
    fn search(&mut self) {
        let version = self.buffer.version();
        let Some(find) = &mut self.find else { return };
        let wanted = (find.query.clone(), find.match_case, version);
        if find.found_for.as_ref() != Some(&wanted) {
            find.matches = self.buffer.find(&find.query, find.match_case);
            find.found_for = Some(wanted);
        }
    }

    fn open_find(&mut self, replacing: bool) {
        let chosen = self.buffer.selected();
        let find = self.find.get_or_insert_with(Find::default);
        find.replacing = replacing;
        find.focus = true;
        // A selected word is what is looked for.
        if let Some(text) = chosen.filter(|t| !t.contains('\n') && t.chars().count() <= 100) {
            find.query = text;
        }
    }

    fn replace_one(&mut self) {
        self.search();
        let Some(find) = &self.find else { return };
        let chosen = self.buffer.selection().range();
        // Only a selection that is a match is replaced; anything else moves to the next one.
        if find.matches.contains(&chosen) {
            let with = find.replacement.clone();
            self.buffer.replace(chosen, &with);
            self.step(true, false);
        } else {
            self.step(true, true);
        }
    }

    pub fn jump(&mut self, line: u32) {
        let line = (line.saturating_sub(1) as usize).min(self.buffer.lines() - 1);
        let at = self.buffer.line_start(line);
        self.buffer.select(at, at);
        self.view.reveal = true;
    }

    fn install(&mut self, path: PathBuf, loaded: Loaded) {
        self.buffer = Buffer::new(&loaded.text);
        self.view = View::default();
        self.path = Some(path);
        self.ending = loaded.ending;
        self.bom = loaded.bom;
        self.modified = loaded.modified;
        self.guess_language();
        if loaded.text.len() > HIGHLIGHT_LIMIT {
            self.set_language(None);
        }
    }
}

/// Questions of the editor's own, with more answers than yes and no.
enum Sheet {
    Unsaved {
        doc: u64,
        after: After,
    },
    Conflict {
        doc: u64,
        path: PathBuf,
        after: After,
    },
    /// The command palette, or the list of languages.
    Pick {
        languages: bool,
        query: String,
        chosen: usize,
    },
}

#[derive(Clone, Copy)]
struct Line;

pub struct Win {
    pub id: u64,
    pub docs: Vec<Doc>,
    pub active: usize,
    closed: Vec<PathBuf>,
    size: usize,
    wrap: bool,
    numbers: bool,
    sheet: Option<Sheet>,
    dialogs: Dialogs<Line>,
    /// The text should take the keyboard.
    focus: bool,
}

impl Win {
    pub fn doc(&mut self) -> &mut Doc {
        let at = self.active.min(self.docs.len() - 1);
        &mut self.docs[at]
    }

    fn position(&self, doc: u64) -> Option<usize> {
        self.docs.iter().position(|d| d.id == doc)
    }

    fn show_tab(&mut self, at: usize) {
        self.active = at.min(self.docs.len() - 1);
        self.focus = true;
    }

    fn busy(&self) -> bool {
        self.sheet.is_some() || self.dialogs.is_open()
    }
}

/// What a file chooser was opened for.
#[derive(Debug)]
enum Asked {
    Open { window: u64 },
    SaveAs { doc: u64, after: After },
}

pub struct Editor {
    pub windows: Vec<Win>,
    settings: Settings,
    spawn: Spawn,
    send: mpsc::Sender<Done>,
    receive: mpsc::Receiver<Done>,
    ctx: ui::Context,
    ids: u64,
    /// The window last in use.
    front: u64,
    asked: Option<Asked>,
    quitting: bool,
    /// Set when the app may go: nothing is left to ask about.
    gone: bool,
    /// Nothing has been opened yet, so the files of last time may come back.
    fresh: bool,
}

impl Editor {
    pub fn new(shell: &mut Shell) -> Self {
        // Ctrl and plus zooms the text, not the whole window.
        shell.ctx.options_mut(|o| o.zoom_with_keyboard = false);
        Self::with(
            shell.ctx.clone(),
            Settings::open("editor"),
            Box::new(|work| {
                std::thread::spawn(work);
            }),
        )
    }

    /// `spawn` runs file work; tests run it on the spot.
    pub fn with(ctx: ui::Context, settings: Settings, spawn: Spawn) -> Self {
        let (send, receive) = mpsc::channel();
        let mut this = Self {
            windows: Vec::new(),
            settings,
            spawn,
            send,
            receive,
            ctx,
            ids: 0,
            front: 0,
            asked: None,
            quitting: false,
            gone: false,
            fresh: true,
        };
        this.new_window();
        this
    }

    fn id(&mut self) -> u64 {
        self.ids += 1;
        self.ids
    }

    fn number(&self) -> usize {
        let used: Vec<usize> = self
            .windows
            .iter()
            .flat_map(|w| &w.docs)
            .filter(|d| d.path.is_none())
            .map(|d| d.number)
            .collect();
        tabs::free_number(&used)
    }

    fn new_window(&mut self) -> usize {
        let number = self.number();
        let (id, doc) = (self.id(), self.id());
        self.windows.push(Win {
            id,
            docs: vec![Doc::new(doc, number)],
            active: 0,
            closed: Vec::new(),
            size: DEFAULT_SIZE,
            wrap: true,
            numbers: true,
            sheet: None,
            dialogs: Dialogs::default(),
            focus: true,
        });
        self.front = id;
        self.windows.len() - 1
    }

    fn window(&self, id: u64) -> Option<usize> {
        self.windows.iter().position(|w| w.id == id)
    }

    fn front(&self) -> usize {
        self.window(self.front).unwrap_or(0)
    }

    fn holding(&self, doc: u64) -> Option<(usize, usize)> {
        self.windows
            .iter()
            .enumerate()
            .find_map(|(w, win)| win.position(doc).map(|d| (w, d)))
    }

    fn new_tab(&mut self, window: usize) -> usize {
        let number = self.number();
        let id = self.id();
        let win = &mut self.windows[window];
        win.docs.push(Doc::new(id, number));
        let at = win.docs.len() - 1;
        win.show_tab(at);
        at
    }

    /// The files open now, to come back to after a restart or a crash.
    fn remember(&mut self) {
        let files: Vec<String> = self
            .windows
            .iter()
            .flat_map(|w| &w.docs)
            .filter_map(|d| d.path.as_deref()?.to_str().map(str::to_string))
            .collect();
        if !self.gone && self.settings.list("session") != files {
            self.settings.set_list("session", &files);
        }
    }

    // ----- opening ---------------------------------------------------------------------------

    /// Shows `path` where it is open already, or opens it in an unused tab of `window`, or a
    /// new one.
    pub fn open_path(&mut self, window: usize, path: PathBuf, line: Option<u32>) {
        let held = self.windows.iter().enumerate().find_map(|(w, win)| {
            let at = win
                .docs
                .iter()
                .position(|d| d.path.as_deref() == Some(path.as_path()))?;
            Some((w, at))
        });
        if let Some((w, at)) = held {
            self.front = self.windows[w].id;
            self.windows[w].show_tab(at);
            if let Some(line) = line {
                self.windows[w].doc().jump(line);
            }
            return;
        }
        let at = match self.windows[window].docs.iter().position(Doc::pristine) {
            Some(at) => {
                self.windows[window].show_tab(at);
                at
            }
            None => self.new_tab(window),
        };
        let doc = &mut self.windows[window].docs[at];
        doc.loading = true;
        doc.path = Some(path.clone());
        let id = doc.id;
        let (send, ctx) = (self.send.clone(), self.ctx.clone());
        (self.spawn)(Box::new(move || {
            let result = editor_core::load(&path);
            let _ = send.send(Done::Loaded {
                doc: id,
                path,
                line,
                result,
            });
            ctx.request_repaint();
        }));
    }

    fn done(&mut self, done: Done) {
        match done {
            Done::Loaded {
                doc,
                path,
                line,
                result,
            } => {
                let Some((w, at)) = self.holding(doc) else {
                    return;
                };
                let win = &mut self.windows[w];
                let doc = &mut win.docs[at];
                doc.loading = false;
                match result {
                    Ok(loaded) => {
                        doc.install(path, loaded);
                        if let Some(line) = line {
                            doc.jump(line);
                        }
                        win.focus = true;
                        self.remember();
                    }
                    Err(error) => {
                        doc.path = None;
                        let name = path
                            .file_name()
                            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                        let reason = match error {
                            LoadError::TooBig(_) => {
                                tr("It is bigger than the editor can hold.").to_string()
                            }
                            LoadError::NotText => {
                                tr("It is not text in UTF-8, so editing it here could damage it.")
                                    .to_string()
                            }
                            LoadError::Io(e) => e.to_string(),
                        };
                        win.dialogs
                            .notice(tr("Can't open this file"), format!("“{name}”\n{reason}"));
                    }
                }
            }
            Done::Saved {
                doc,
                path,
                state,
                after,
                outcome,
            } => self.saved(doc, path, state, after, outcome.0),
        }
    }

    // ----- saving ----------------------------------------------------------------------------

    /// Saves a document, then does `after`. Nothing more happens if saving fails or is turned
    /// down.
    pub fn save(&mut self, doc: u64, after: After, desktop: &nodalix_nui::Desktop) {
        let Some((w, at)) = self.holding(doc) else {
            return;
        };
        let held = &self.windows[w].docs[at];
        if held.loading {
            return;
        }
        match held.path.clone() {
            Some(path) => self.write(doc, path, false, after),
            None => self.save_as(doc, after, desktop),
        }
    }

    fn save_as(&mut self, doc: u64, after: After, desktop: &nodalix_nui::Desktop) {
        let Some((w, at)) = self.holding(doc) else {
            return;
        };
        let held = &self.windows[w].docs[at];
        if held.loading {
            return;
        }
        desktop.save_document(tr("Save as…"), &held.name(), held.folder().as_deref());
        self.asked = Some(Asked::SaveAs { doc, after });
    }

    fn write(&mut self, doc: u64, path: PathBuf, force: bool, after: After) {
        let Some((w, at)) = self.holding(doc) else {
            return;
        };
        let held = &mut self.windows[w].docs[at];
        if std::mem::replace(&mut held.saving, true) {
            return;
        }
        let text = held.buffer.text();
        let (ending, bom, read_at) = (held.ending, held.bom, held.modified);
        let state = held.buffer.state();
        let (send, ctx) = (self.send.clone(), self.ctx.clone());
        (self.spawn)(Box::new(move || {
            let saved = if !force && editor_core::changed_on_disk(&path, read_at) {
                Saved::Conflict
            } else {
                match editor_core::save(&path, &editor_core::encode(&text, ending, bom)) {
                    Ok(time) => Saved::Done(time),
                    Err(e) => Saved::Failed(e.to_string()),
                }
            };
            let _ = send.send(Done::Saved {
                doc,
                path,
                state,
                after,
                outcome: Outcome(saved),
            });
            ctx.request_repaint();
        }));
    }

    fn saved(&mut self, doc: u64, path: PathBuf, state: u64, after: After, saved: Saved) {
        let Some((w, at)) = self.holding(doc) else {
            return;
        };
        let win = &mut self.windows[w];
        let held = &mut win.docs[at];
        held.saving = false;
        match saved {
            Saved::Done(time) => {
                let renamed = held.path.as_deref() != Some(path.as_path());
                held.path = Some(path);
                held.modified = time;
                // Typing that went on while it was being written stays unsaved.
                held.buffer.saved_as(state);
                if renamed {
                    held.guess_language();
                }
                self.remember();
                match after {
                    After::Nothing => {}
                    After::CloseTab => self.drop_tab(doc),
                    After::CloseWindow => self.close_window(w),
                }
            }
            Saved::Conflict => {
                win.sheet = Some(Sheet::Conflict { doc, path, after });
            }
            Saved::Failed(reason) => {
                win.dialogs.notice(tr("Can't save this file"), reason);
                self.quitting = false;
            }
        }
    }

    // ----- closing ---------------------------------------------------------------------------

    /// Takes a tab out, asking first if it has changes to save.
    pub fn close_tab(&mut self, doc: u64) {
        let Some((w, at)) = self.holding(doc) else {
            return;
        };
        if !self.windows[w].docs[at].buffer.modified() {
            return self.drop_tab(doc);
        }
        let win = &mut self.windows[w];
        win.show_tab(at);
        win.sheet = Some(Sheet::Unsaved {
            doc,
            after: After::CloseTab,
        });
    }

    /// Takes a tab out. The window goes with its last one.
    fn drop_tab(&mut self, doc: u64) {
        let Some((w, at)) = self.holding(doc) else {
            return;
        };
        let win = &mut self.windows[w];
        if let Some(path) = win.docs[at].path.clone() {
            win.closed.push(path);
        }
        match tabs::after_close(win.docs.len(), win.active, at) {
            Some(next) => {
                win.docs.remove(at);
                win.show_tab(next);
                self.remember();
            }
            None => {
                // The tab goes with the window: it is not one to come back to.
                win.docs[at] = Doc::new(doc, win.docs[at].number);
                self.close_window(w);
            }
        }
    }

    /// Closes a window, asking about each file with changes first.
    pub fn close_window(&mut self, window: usize) {
        let Some(win) = self.windows.get_mut(window) else {
            return;
        };
        if let Some(at) = win.docs.iter().position(|d| d.buffer.modified()) {
            win.show_tab(at);
            let doc = win.docs[at].id;
            win.sheet = Some(Sheet::Unsaved {
                doc,
                after: After::CloseWindow,
            });
            return;
        }
        if self.windows.len() > 1 && !self.quitting {
            self.windows.remove(window);
            self.remember();
        } else if self.quitting {
            self.quit();
        } else {
            // The last window's files are the ones to come back to.
            self.remember();
            self.gone = true;
            self.ctx
                .send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
        }
    }

    /// Ends the app once every file with changes has been settled.
    fn quit(&mut self) {
        self.quitting = true;
        let unsaved = self.windows.iter_mut().find_map(|win| {
            let at = win.docs.iter().position(|d| d.buffer.modified())?;
            win.show_tab(at);
            let doc = win.docs[at].id;
            win.sheet = Some(Sheet::Unsaved {
                doc,
                after: After::CloseWindow,
            });
            Some(win.id)
        });
        if unsaved.is_none() {
            self.remember();
            self.gone = true;
            self.ctx
                .send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
        }
    }

    /// Loses the changes of `doc` and goes on with what was being done.
    fn discard(&mut self, doc: u64, after: After) {
        let Some((w, at)) = self.holding(doc) else {
            return;
        };
        let held = &mut self.windows[w].docs[at];
        held.buffer.saved_as(held.buffer.state());
        match after {
            After::Nothing => {}
            After::CloseTab => self.drop_tab(doc),
            After::CloseWindow => self.close_window(w),
        }
    }

    // ----- commands --------------------------------------------------------------------------

    pub fn run(&mut self, window: usize, command: Command, shell: &mut Shell) {
        let Some(win) = self.windows.get_mut(window) else {
            return;
        };
        let count = win.docs.len();
        match command {
            Command::NewTab => {
                self.new_tab(window);
            }
            Command::CloseTab => {
                let doc = win.doc().id;
                self.close_tab(doc);
            }
            Command::ReopenTab => {
                if let Some(path) = win.closed.pop() {
                    self.open_path(window, path, None);
                }
            }
            Command::NextTab => win.show_tab(tabs::step(count, win.active, 1)),
            Command::PreviousTab => win.show_tab(tabs::step(count, win.active, -1)),
            Command::Tab(at) => {
                if at < count {
                    win.show_tab(at);
                }
            }
            Command::Open => {
                let folder = win.doc().folder();
                shell.desktop.open_documents(tr("Open…"), folder.as_deref());
                self.asked = Some(Asked::Open { window: win.id });
            }
            Command::Save => {
                let doc = win.doc().id;
                self.save(doc, After::Nothing, &shell.desktop);
            }
            Command::SaveAs => {
                let doc = win.doc().id;
                self.save_as(doc, After::Nothing, &shell.desktop);
            }
            Command::Print => {
                let doc = win.doc();
                let text = doc
                    .buffer
                    .text()
                    .replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;");
                match print::text_to_pdf(&format!("<tt>{text}</tt>")) {
                    Ok(file) => shell.desktop.print(&doc.name(), file),
                    Err(error) => win.dialogs.notice(tr("Can't print"), error),
                }
            }
            Command::NewWindow => {
                self.new_window();
            }
            Command::Find => {
                let doc = win.doc();
                if doc.find.as_ref().is_some_and(|f| !f.replacing) {
                    doc.find = None;
                    win.focus = true;
                } else {
                    doc.open_find(false);
                }
            }
            Command::Replace => win.doc().open_find(true),
            Command::FindNext => win.doc().step(true, false),
            Command::FindPrevious => win.doc().step(false, false),
            Command::GoToLine => {
                win.dialogs.present(Dialog::Text {
                    heading: tr("Go to line").into(),
                    text: String::new(),
                    accept: tr("Go to line").into(),
                    ask: Line,
                });
            }
            Command::Palette | Command::Language => {
                win.sheet = Some(Sheet::Pick {
                    languages: command == Command::Language,
                    query: String::new(),
                    chosen: 0,
                });
            }
            Command::ZoomIn => win.size = (win.size + 1).min(SIZES.len() - 1),
            Command::ZoomOut => win.size = win.size.saturating_sub(1),
            Command::ZoomReset => win.size = DEFAULT_SIZE,
            Command::Wrap => win.wrap = !win.wrap,
            Command::LineNumbers => win.numbers = !win.numbers,
            Command::Restore => {
                let on = self.settings.flag("restore", true);
                self.settings.set_flag("restore", !on);
            }
            Command::Shortcuts => win.dialogs.present(Dialog::Shortcuts(SECTIONS)),
            Command::About => win.dialogs.present(Dialog::About {
                name: tr("Text Editor").into(),
                comments: tr("A plain text and code editor for Nodalix.").into(),
                version: env!("CARGO_PKG_VERSION"),
                icon: "edit",
            }),
            Command::Quit => self.quit(),
        }
        self.ctx.request_repaint();
    }
}

// App commands remain the editor's own, including its file chooser, conflict
// checks and unsaved changes prompt. D-Bus never provides a filename or text.
const APP_MENU: &[(&str, &str, &str, Command)] = &[
    ("File", "New tab", "new-tab", Command::NewTab),
    ("File", "New window", "new-window", Command::NewWindow),
    ("File", "Open…", "open", Command::Open),
    ("File", "Save", "save", Command::Save),
    ("File", "Save as…", "save-as", Command::SaveAs),
    ("File", "Close tab", "close-tab", Command::CloseTab),
    ("Editing", "Find", "find", Command::Find),
    ("Editing", "Find and replace", "replace", Command::Replace),
    ("Editing", "Go to line", "go-to-line", Command::GoToLine),
    ("View", "Wrap lines", "wrap", Command::Wrap),
    ("View", "Line numbers", "line-numbers", Command::LineNumbers),
];

impl Screen for Editor {
    fn app_menu(&self) -> Vec<appmenu::Item> {
        APP_MENU
            .iter()
            .map(|&(section, label, name, _)| (tr(section), tr(label), name))
            .chain(appmenu::standard())
            .collect()
    }

    fn app_menu_enabled(&self) -> bool {
        !self.gone
            && !self.quitting
            && self.asked.is_none()
            && self.windows.get(self.front()).is_some_and(|win| {
                !win.busy()
                    && win
                        .docs
                        .get(win.active)
                        .is_some_and(|d| !d.loading && !d.saving)
            })
    }

    fn menu_action(&mut self, name: &str, shell: &mut Shell) {
        if !self.app_menu_enabled() {
            return;
        }
        let window = self.front();
        let command = match name {
            "zoom-in" => Some(Command::ZoomIn),
            "zoom-out" => Some(Command::ZoomOut),
            "zoom-reset" => Some(Command::ZoomReset),
            _ => APP_MENU
                .iter()
                .find(|item| item.2 == name)
                .map(|item| item.3),
        };
        if let Some(command) = command {
            self.run(window, command, shell);
        } else {
            let viewport = if window == 0 {
                ViewportId::ROOT
            } else {
                ViewportId::from_hash_of(("editor window", self.windows[window].id))
            };
            appmenu::perform(&shell.ctx, viewport, name);
        }
    }

    fn ui(&mut self, ui: &mut Ui, shell: &mut Shell) {
        if std::mem::take(&mut self.fresh) {
            self.restore();
        }
        while let Ok(done) = self.receive.try_recv() {
            self.done(done);
        }
        let ctx = ui.ctx().clone();
        if ui.input(|i| i.viewport().focused == Some(true)) {
            self.front = self.windows[0].id;
        }
        self.drops(&ctx, 0);
        self.draw(ui, shell, 0);
        self.others(&ctx, shell);
    }

    fn open(&mut self, arguments: &[String], _shell: &mut Shell) {
        self.fresh = false;
        let window = self.front();
        let mut line = None;
        let mut options = true;
        for argument in arguments {
            let path = PathBuf::from(argument);
            // `+12` and `--` arrive made into paths like any other argument.
            let option = path
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|_| options && !path.exists());
            if option == Some("--") {
                options = false;
                continue;
            }
            if let Some(n) = option.and_then(|o| o.strip_prefix('+')?.parse::<u32>().ok()) {
                line = Some(n);
                continue;
            }
            self.open_path(window, path, line.take());
        }
    }

    fn reply(&mut self, reply: Reply, shell: &mut Shell) {
        match (reply, self.asked.take()) {
            (Reply::Files(files), Some(Asked::Open { window })) => {
                let at = self.window(window).unwrap_or(0);
                for path in files {
                    self.open_path(at, path, None);
                }
            }
            (Reply::Files(files), Some(Asked::SaveAs { doc, after })) => {
                match files.into_iter().next() {
                    // The dialog has already asked about replacing a file that is there.
                    Some(path) => self.write(doc, path, true, after),
                    None => self.quitting = false,
                }
            }
            (Reply::Failed(_, error), _) => {
                let at = self.front();
                self.windows[at]
                    .dialogs
                    .notice(tr("Something went wrong"), error);
                self.quitting = false;
            }
            (_, asked) => self.asked = asked,
        }
        let _ = shell;
    }

    fn close(&mut self, _shell: &mut Shell) -> bool {
        if self.gone {
            return true;
        }
        if self.windows.len() == 1 && !self.windows[0].docs.iter().any(|d| d.buffer.modified()) {
            self.remember();
            self.gone = true;
            return true;
        }
        self.close_window(0);
        false
    }

    fn title(&self) -> String {
        self.windows
            .first()
            .and_then(|w| w.docs.get(w.active))
            .map_or_else(|| tr("Text Editor").to_string(), Doc::shown_name)
    }
}

impl Editor {
    /// Brings back the files that were open last, unless asked not to.
    fn restore(&mut self) {
        if !self.settings.flag("restore", true) {
            return;
        }
        for path in self.settings.list("session") {
            let path = PathBuf::from(path);
            if path.is_file() {
                self.open_path(0, path, None);
            }
        }
    }
}
