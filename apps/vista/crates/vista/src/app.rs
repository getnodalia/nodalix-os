//! The window: which file is showing, how it was read, and everything that can be done with it.

use std::path::{Path, PathBuf};
use std::sync::mpsc;

use editor_core::buffer::Buffer;
use editor_core::highlight::{self, Colouring};
use gio::prelude::FileExt;
use nodalix_code::View;
use nodalix_nui::dialogs::{Dialog, Dialogs};
use nodalix_nui::ui::{self, Key, Modifiers, Ui, ViewportCommand};
use nodalix_nui::{accel, print, Reply, Screen, Shell};
use vista_core::trim::{self, Cut, Method, TrimError};
use vista_core::{classify, text as core_text, Kind, Playlist};

use crate::document::{Document, Refused};
use crate::i18n::{tr, SECTIONS};
use crate::media::Player;
use crate::pdf::{PageAction, Pdf};
use crate::photo::Photo;
use crate::pixels;
use vista_core::raster::Raster;

mod draw;

/// Seconds a slideshow stays on each picture.
const SLIDE: f64 = 4.0;
/// The sizes the zoom keys step through for text, in points.
const SIZES: [f32; 9] = [9.0, 10.0, 11.0, 12.0, 13.0, 15.0, 18.0, 22.0, 28.0];
const DEFAULT_SIZE: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Command {
    Previous,
    Next,
    OpenDefault,
    OpenWith,
    Reveal,
    Info,
    Print,
    Save,
    SaveAs,
    Choose,
    Undo,
    Redo,
    Copy,
    Find,
    Sidebar,
    Note,
    Edit,
    SaveTrimmed,
    Page(PageAction),
    Slideshow,
    Fullscreen,
    ZoomIn,
    ZoomOut,
    ZoomFit,
    ActualSize,
    PageUp,
    PageDown,
    Escape,
    Space,
    Shortcuts,
    About,
}

const KEYS: &[(&str, Command)] = &[
    ("<Control>f", Command::Find),
    ("<Control><Shift>s", Command::SaveAs),
    ("<Control>s", Command::Save),
    ("<Control><Shift>z", Command::Redo),
    ("<Control>y", Command::Redo),
    ("<Control>z", Command::Undo),
    ("<Control>i", Command::Info),
    ("<Control>p", Command::Print),
    ("<Control>o", Command::Choose),
    ("F9", Command::Sidebar),
    ("F5", Command::Slideshow),
    ("F11", Command::Fullscreen),
    ("F", Command::Fullscreen),
    ("Enter", Command::OpenDefault),
    ("Left", Command::Previous),
    ("Right", Command::Next),
    ("Plus", Command::ZoomIn),
    ("Equals", Command::ZoomIn),
    ("Minus", Command::ZoomOut),
    ("0", Command::ZoomFit),
    ("1", Command::ActualSize),
    ("Escape", Command::Escape),
    ("Space", Command::Space),
];

/// Work done away from the window, so that a slow disk never freezes it.
pub type Spawn = Box<dyn Fn(Box<dyn FnOnce() + Send>)>;

/// What is known about the file showing.
#[derive(Clone, Default)]
pub struct Meta {
    pub name: String,
    pub mime: String,
    pub size: Option<u64>,
    pub modified: Option<i64>,
}

/// What a file turned out to be, read off the window's thread.
pub enum What {
    Picture(Raster),
    Pdf,
    Video,
    Audio,
    Text {
        text: String,
        truncated: bool,
    },
    /// Nothing to draw: what to say instead of the kind of file, and what a folder holds.
    Card {
        note: Option<&'static str>,
        items: Option<usize>,
    },
}

pub struct Reading {
    pub buffer: Buffer,
    pub view: View,
    pub colouring: Option<Colouring>,
    pub language: Option<&'static str>,
    pub truncated: bool,
    /// Prose wraps; code does not.
    pub wrap: bool,
    /// The text should take the keyboard.
    focus: bool,
}

pub enum Content {
    Empty,
    /// Since when, in the input's clock.
    Loading(f64),
    Picture(Box<Photo>),
    Pdf(Box<Pdf>),
    Media(Box<Player>),
    Text(Box<Reading>),
    Card {
        note: Option<&'static str>,
        items: Option<usize>,
    },
}

/// What a thread came back with, for the file that was showing when it was asked.
enum Done {
    Loaded(u64, Meta, What),
    Inserted(u64, Result<Vec<u8>, String>),
    Trimmed(u64, String, Result<(), TrimError>),
}

/// What to do once the changes have been saved or thrown away.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Then {
    Open(Vec<PathBuf>),
    Step(isize),
    Close,
    Slideshow,
}

/// Windows of the viewer's own, over the file.
pub enum Sheet {
    Unsaved(Then),
    Info(Vec<(&'static str, String)>),
}

/// What a file chooser was opened for.
#[derive(Debug)]
enum Asked {
    Open,
    SaveAs(Option<Then>),
    Insert,
    SaveTrim(Cut, bool),
}

pub struct Vista {
    pub playlist: Option<Playlist>,
    pub content: Content,
    pub meta: Meta,
    /// Counts what has been asked for; an answer for an older number is dropped.
    generation: u64,
    spawn: Spawn,
    send: mpsc::Sender<Done>,
    receive: mpsc::Receiver<Done>,
    ctx: ui::Context,
    pub dialogs: Dialogs<()>,
    pub sheet: Option<Sheet>,
    asked: Option<Asked>,
    /// When the slideshow last turned, while one runs.
    pub slideshow: Option<f64>,
    pub fullscreen: bool,
    size: usize,
    /// Set once the window may close without asking about changes.
    closing: bool,
    /// Nothing is heard, for tests.
    silent: bool,
}

impl Vista {
    pub fn new(shell: &mut Shell) -> Self {
        // Ctrl and plus zooms what is shown, not the whole window.
        shell.ctx.options_mut(|o| o.zoom_with_keyboard = false);
        Self::with(
            shell.ctx.clone(),
            Box::new(|work| {
                std::thread::spawn(work);
            }),
            false,
        )
    }

    /// `spawn` runs file work; tests run it on the spot and without sound.
    pub fn with(ctx: ui::Context, spawn: Spawn, silent: bool) -> Self {
        let (send, receive) = mpsc::channel();
        Self {
            playlist: None,
            content: Content::Empty,
            meta: Meta::default(),
            generation: 0,
            spawn,
            send,
            receive,
            ctx,
            dialogs: Dialogs::default(),
            sheet: None,
            asked: None,
            slideshow: None,
            fullscreen: false,
            size: DEFAULT_SIZE,
            closing: false,
            silent,
        }
    }

    pub fn path(&self) -> Option<PathBuf> {
        self.playlist.as_ref().map(|p| p.current().to_path_buf())
    }

    pub fn position(&self) -> (usize, usize) {
        self.playlist.as_ref().map_or((0, 0), Playlist::position)
    }

    /// There are changes that are not saved, to a PDF or to a picture.
    pub fn modified(&self) -> bool {
        match &self.content {
            Content::Pdf(pdf) => pdf.document.is_modified(),
            Content::Picture(photo) => photo.is_modified(),
            _ => false,
        }
    }

    fn now(&self) -> f64 {
        self.ctx.input(|i| i.time)
    }

    // ----- opening ---------------------------------------------------------------------------

    fn open_now(&mut self, paths: &[PathBuf]) {
        self.playlist = Playlist::for_paths(paths);
        if self.playlist.is_some() {
            self.load();
        } else {
            self.content = Content::Empty;
            self.meta = Meta::default();
        }
    }

    /// Reads the file now showing, on a thread.
    fn load(&mut self) {
        let Some(path) = self.path() else {
            return;
        };
        self.generation += 1;
        let generation = self.generation;
        // What was showing goes at once: a sound stops.
        self.content = Content::Loading(self.now());
        self.meta = Meta {
            name: name_of(&path),
            ..Meta::default()
        };
        let (send, ctx) = (self.send.clone(), self.ctx.clone());
        (self.spawn)(Box::new(move || {
            let (meta, what) = read(&path);
            let _ = send.send(Done::Loaded(generation, meta, what));
            ctx.request_repaint();
        }));
    }

    fn done(&mut self, done: Done) {
        match done {
            Done::Loaded(generation, meta, what) if generation == self.generation => {
                self.meta = meta;
                self.show_what(what);
            }
            Done::Inserted(generation, result) if generation == self.generation => {
                let Content::Pdf(pdf) = &mut self.content else {
                    return;
                };
                if let Err(reason) = result.and_then(|bytes| pdf.insert(bytes)) {
                    self.dialogs.notice(tr("Can't change the pages"), reason);
                }
            }
            Done::Trimmed(generation, name, result) if generation == self.generation => {
                let Content::Media(player) = &mut self.content else {
                    return;
                };
                let Some(trim) = &mut player.trim else { return };
                trim.saving = false;
                trim.status = match result {
                    Ok(()) => format!("{} “{name}”", tr("Saved")),
                    Err(error) => trim_complaint(error),
                };
            }
            // The answer is for a file that is no longer showing.
            _ => {}
        }
    }

    fn show_what(&mut self, what: What) {
        let Some(path) = self.path() else {
            return;
        };
        let card = |note| Content::Card {
            note: Some(note),
            items: None,
        };
        self.content = match what {
            What::Picture(raster) => Content::Picture(Box::new(Photo::new(raster))),
            What::Pdf => match Document::open(&path) {
                Ok(document) => Content::Pdf(Box::new(Pdf::new(document))),
                Err(Refused::Locked) => card("This PDF is protected with a password."),
                Err(Refused::Broken) => card("Can't show this file"),
            },
            What::Video | What::Audio => {
                let video = matches!(what, What::Video);
                match Player::new(&self.ctx, &path, video, self.silent) {
                    Ok(player) => Content::Media(Box::new(player)),
                    Err(_) => card("Can't show this file"),
                }
            }
            What::Text { text, truncated } => {
                let text = text.replace("\r\n", "\n");
                let buffer = Buffer::new(&text);
                let language = highlight::language_of(&path, &buffer.line(0));
                Content::Text(Box::new(Reading {
                    buffer,
                    view: View::default(),
                    colouring: None,
                    language,
                    truncated,
                    wrap: matches!(
                        self.meta.mime.as_str(),
                        "text/plain" | "text/markdown" | "text/x-markdown" | "text/html"
                    ),
                    focus: true,
                }))
            }
            What::Card { note, items } => Content::Card { note, items },
        };
    }

    fn step_now(&mut self, by: isize) {
        if self.playlist.as_mut().is_some_and(|p| p.step(by)) {
            self.load();
            if self.slideshow.is_some() {
                self.slideshow = Some(self.now());
            }
        }
    }

    // ----- leaving what has changes ----------------------------------------------------------

    /// Does `then` at once, or once the person has said what to do about changes that are not
    /// saved: save them, throw them away, or stay.
    pub fn confirm(&mut self, then: Then, shell: &mut Shell) {
        if self.modified() {
            self.sheet = Some(Sheet::Unsaved(then));
            self.ctx.request_repaint();
        } else {
            self.then(then, shell);
        }
    }

    fn then(&mut self, then: Then, shell: &mut Shell) {
        match then {
            Then::Open(paths) => self.open_now(&paths),
            Then::Step(by) => self.step_now(by),
            Then::Close => {
                self.closing = true;
                self.ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            Then::Slideshow => self.start_slideshow(shell),
        }
    }

    fn discard(&mut self) {
        match &mut self.content {
            Content::Pdf(pdf) => pdf.document.forget_changes(),
            Content::Picture(photo) => photo.forget_changes(),
            _ => {}
        }
    }

    // ----- saving ----------------------------------------------------------------------------

    /// Writes the changes into the file. `then` is done once they are written.
    fn save(&mut self, then: Option<Then>, shell: &mut Shell) {
        let Some(path) = self.path() else {
            return;
        };
        let written = match &mut self.content {
            Content::Picture(photo) => {
                // A picture in a format that cannot be written is saved as another file.
                if !Photo::can_write(&path) {
                    return self.save_as(then, shell);
                }
                pixels::save(photo.raster(), &path).map(|()| photo.saved())
            }
            Content::Pdf(pdf) => pdf.document.save_to(&path).and_then(|()| {
                if !pdf.document.reload(&path) {
                    return Err(String::new());
                }
                pdf.pages_changed();
                Ok(())
            }),
            _ => return,
        };
        self.written(written, then, shell);
    }

    fn written(&mut self, written: Result<(), String>, then: Option<Then>, shell: &mut Shell) {
        match written {
            Ok(()) => {
                if let Some(then) = then {
                    self.then(then, shell);
                }
            }
            Err(reason) => self.dialogs.notice(tr("Can't save this file"), reason),
        }
    }

    /// Asks where to write a copy. Without `then`, the window moves on to the copy.
    fn save_as(&mut self, then: Option<Then>, shell: &mut Shell) {
        let Some(path) = self.path() else {
            return;
        };
        let mut name = name_of(&path);
        match &self.content {
            Content::Picture(_) if !Photo::can_write(&path) => {
                let stem = path.file_stem().unwrap_or_default().to_string_lossy();
                name = format!("{stem}.png");
            }
            Content::Picture(_) | Content::Pdf(_) => {}
            _ => return,
        }
        shell
            .desktop
            .save_document(tr("Save as…"), &name, path.parent());
        self.asked = Some(Asked::SaveAs(then));
    }

    fn save_copy(&mut self, dest: PathBuf, then: Option<Then>, shell: &mut Shell) {
        let written = match &mut self.content {
            Content::Picture(photo) => pixels::save(photo.raster(), &dest).map(|()| photo.saved()),
            Content::Pdf(pdf) => pdf
                .document
                .save_to(&dest)
                .map(|()| pdf.document.forget_changes()),
            _ => return,
        };
        // What was changed is in the new file; the window moves to it.
        let then = then.or_else(|| Some(Then::Open(vec![dest])));
        self.written(written, then, shell);
    }

    // ----- the slideshow ---------------------------------------------------------------------

    /// Shows the pictures one after another, full screen, starting at this one or the next.
    fn start_slideshow(&mut self, shell: &mut Shell) {
        let on_picture = self.path().is_some_and(|p| is_picture(&p));
        if !on_picture {
            if !self
                .playlist
                .as_mut()
                .is_some_and(|p| p.advance(is_picture))
            {
                return;
            }
            self.load();
        }
        let _ = shell;
        self.set_fullscreen(true);
        self.slideshow = Some(self.now());
    }

    fn stop_slideshow(&mut self) {
        if self.slideshow.take().is_some() {
            self.set_fullscreen(false);
        }
    }

    fn turn_slides(&mut self) {
        let Some(since) = self.slideshow else { return };
        let wait = since + SLIDE - self.now();
        if wait > 0.0 {
            self.ctx
                .request_repaint_after(std::time::Duration::from_secs_f64(wait));
            return;
        }
        self.slideshow = Some(self.now());
        // A picture being changed is left on screen.
        if !self.modified()
            && self
                .playlist
                .as_mut()
                .is_some_and(|p| p.advance(is_picture))
        {
            self.load();
        }
        self.ctx
            .request_repaint_after(std::time::Duration::from_secs_f64(SLIDE));
    }

    fn set_fullscreen(&mut self, on: bool) {
        self.fullscreen = on;
        self.ctx.send_viewport_cmd(ViewportCommand::Fullscreen(on));
    }

    // ----- printing and information ----------------------------------------------------------

    fn print(&mut self, shell: &mut Shell) {
        let Some(path) = self.path() else {
            return;
        };
        let temp = glib::user_runtime_dir().join(format!(
            "nodalix-vista-print-{}-{}.pdf",
            std::process::id(),
            glib::monotonic_time()
        ));
        let made = match &self.content {
            Content::Pdf(pdf) => pdf.document.save_to(&temp),
            Content::Picture(photo) => pixels::page(photo.raster(), &temp, print::paper()),
            _ => return,
        };
        match made {
            Ok(()) => shell.desktop.print(&name_of(&path), temp),
            Err(reason) => self.dialogs.notice(tr("Can't print"), reason),
        }
    }

    /// What "Information" shows about the file on screen.
    pub fn details(&self) -> Vec<(&'static str, String)> {
        let Some(path) = self.path() else {
            return Vec::new();
        };
        let mut lines = vec![(tr("Name"), self.meta.name.clone())];
        if !self.meta.mime.is_empty() {
            let kind = gio::content_type_get_description(&self.meta.mime);
            lines.push((tr("Kind"), kind.to_string()));
        }
        if let Some(size) = self.meta.size {
            lines.push((tr("Size"), archivador_core::format::size(size)));
        }
        match &self.content {
            Content::Picture(photo) => {
                let (width, height) = photo.size();
                let many = vista_core::info::megapixels(
                    width as i32,
                    height as i32,
                    nodalix_base::spanish(),
                )
                .map_or_else(String::new, |m| format!(" ({m})"));
                lines.push((tr("Dimensions"), format!("{width} × {height}{many}")));
            }
            Content::Pdf(pdf) => {
                lines.push((tr("Pages"), pdf.pages().to_string()));
                let (title, author) = pdf.document.about();
                lines.extend(title.map(|t| (tr("Title"), t)));
                lines.extend(author.map(|a| (tr("Author"), a)));
            }
            Content::Media(player) => {
                let seconds = player.duration();
                if seconds >= 1.0 {
                    let text = vista_core::info::duration(seconds as i64);
                    lines.push((tr("Duration"), text));
                }
            }
            _ => {}
        }
        if let Some(modified) = self.meta.modified.and_then(when) {
            lines.push((tr("Modified"), modified));
        }
        if let Some(folder) = path.parent() {
            lines.push((tr("Folder"), tidy(folder)));
        }
        lines
    }

    // ----- commands --------------------------------------------------------------------------

    pub fn run(&mut self, command: Command, shell: &mut Shell) {
        match command {
            Command::Previous => self.confirm(Then::Step(-1), shell),
            Command::Next => self.confirm(Then::Step(1), shell),
            Command::Choose => {
                let folder = self.path().and_then(|p| p.parent().map(Path::to_path_buf));
                shell
                    .desktop
                    .open_documents(tr("Open file…"), folder.as_deref());
                self.asked = Some(Asked::Open);
            }
            Command::OpenDefault => {
                if let Some(path) = self.path() {
                    shell.desktop.open_uri(&gio::File::for_path(path).uri());
                }
            }
            Command::OpenWith => {
                if let Some(path) = self.path() {
                    shell.desktop.open_with(&path);
                }
            }
            Command::Reveal => {
                if let Some(path) = self.path() {
                    shell.desktop.reveal(&path);
                }
            }
            Command::Info => {
                let lines = self.details();
                if !lines.is_empty() {
                    self.sheet = Some(Sheet::Info(lines));
                }
            }
            Command::Print => self.print(shell),
            Command::Save => {
                if self.modified() {
                    self.save(None, shell);
                }
            }
            Command::SaveAs => self.save_as(None, shell),
            Command::Undo => match &mut self.content {
                Content::Pdf(pdf) => pdf.undo(),
                Content::Picture(photo) => photo.undo(),
                _ => {}
            },
            Command::Redo => {
                if let Content::Picture(photo) = &mut self.content {
                    photo.redo();
                }
            }
            Command::Copy => {
                if let Content::Pdf(pdf) = &self.content {
                    pdf.copy(&self.ctx);
                }
            }
            Command::Find => {
                if let Content::Pdf(pdf) = &mut self.content {
                    pdf.show_find();
                }
            }
            Command::Sidebar => {
                if let Content::Pdf(pdf) = &mut self.content {
                    pdf.sidebar = !pdf.sidebar;
                }
            }
            Command::Note => {
                if let Content::Pdf(pdf) = &mut self.content {
                    let on = pdf.note_mode();
                    pdf.set_note_mode(!on);
                }
            }
            Command::Edit => match &mut self.content {
                Content::Picture(photo) => {
                    let on = photo.editing;
                    photo.set_editing(!on);
                }
                Content::Media(player) => {
                    let on = player.trim.as_ref().is_some_and(|t| t.open);
                    player.set_trimming(!on);
                }
                _ => {}
            },
            Command::SaveTrimmed => self.ask_trim(shell),
            Command::Page(action) => {
                let Content::Pdf(pdf) = &mut self.content else {
                    return;
                };
                let page = pdf.current_page() - 1;
                self.page(page, action, shell);
            }
            Command::Slideshow => {
                if self.slideshow.is_some() {
                    self.stop_slideshow();
                } else {
                    self.confirm(Then::Slideshow, shell);
                }
            }
            Command::Fullscreen => {
                if self.slideshow.is_some() {
                    self.stop_slideshow();
                } else {
                    self.set_fullscreen(!self.fullscreen);
                }
            }
            Command::ZoomIn => match &mut self.content {
                Content::Picture(photo) => photo.zoom.by(1.25),
                Content::Pdf(pdf) => pdf.zoom_in(),
                Content::Text(_) => self.size = (self.size + 1).min(SIZES.len() - 1),
                _ => {}
            },
            Command::ZoomOut => match &mut self.content {
                Content::Picture(photo) => photo.zoom.by(0.8),
                Content::Pdf(pdf) => pdf.zoom_out(),
                Content::Text(_) => self.size = self.size.saturating_sub(1),
                _ => {}
            },
            Command::ZoomFit => match &mut self.content {
                Content::Picture(photo) => photo.zoom.fit(),
                Content::Pdf(pdf) => pdf.reset_zoom(),
                Content::Text(_) => self.size = DEFAULT_SIZE,
                _ => {}
            },
            Command::ActualSize => {
                if let Content::Picture(photo) = &mut self.content {
                    photo.zoom.set(1.0);
                }
            }
            Command::PageUp | Command::PageDown => {
                if let Content::Pdf(pdf) = &mut self.content {
                    pdf.scroll_pages(if command == Command::PageDown {
                        1.0
                    } else {
                        -1.0
                    });
                }
            }
            Command::Escape => self.escape(shell),
            Command::Space => {
                if self.slideshow.is_some() {
                    self.stop_slideshow();
                } else {
                    self.confirm(Then::Close, shell);
                }
            }
            Command::Shortcuts => self.dialogs.present(Dialog::Shortcuts(SECTIONS)),
            Command::About => self.dialogs.present(Dialog::About {
                name: tr("Preview").into(),
                comments: tr("A file previewer for Nodalix.").into(),
                version: env!("CARGO_PKG_VERSION"),
                icon: "image",
            }),
        }
        self.ctx.request_repaint();
    }

    /// Leaves the innermost thing that is open: the slideshow, a search, a note, the full
    /// screen and then the window.
    fn escape(&mut self, shell: &mut Shell) {
        if self.slideshow.is_some() {
            return self.stop_slideshow();
        }
        match &mut self.content {
            Content::Pdf(pdf) => {
                if pdf.leave() {
                    return;
                }
                if pdf.note_mode() {
                    return pdf.set_note_mode(false);
                }
            }
            Content::Picture(photo) if photo.is_typing() => return photo.stop_typing(),
            _ => {}
        }
        if self.fullscreen {
            self.set_fullscreen(false);
        } else {
            self.confirm(Then::Close, shell);
        }
    }

    /// Does something to page `page` (from 0) of the PDF.
    fn page(&mut self, page: i32, action: PageAction, shell: &mut Shell) {
        if action == PageAction::Insert {
            shell
                .desktop
                .choose_files(tr("Insert pages from file…"), "PDF", &["application/pdf"]);
            self.asked = Some(Asked::Insert);
            return;
        }
        let Content::Pdf(pdf) = &mut self.content else {
            return;
        };
        if action == PageAction::Delete && pdf.pages() <= 1 {
            return;
        }
        if let Err(reason) = pdf.change_pages(page, action) {
            self.dialogs.notice(tr("Can't change the pages"), reason);
        }
    }

    /// Takes the keys that act on the file before anything else sees them.
    fn keys(&mut self, ctx: &ui::Context, shell: &mut Shell) {
        if self.dialogs.is_open() || self.sheet.is_some() || ui::Popup::is_any_open(ctx) {
            return;
        }
        let escape =
            |ctx: &ui::Context| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        let typing = ctx.text_edit_focused()
            || matches!(&self.content, Content::Picture(p) if p.is_typing());
        if typing {
            // Words are being typed, in the find bar or a note: the keys are theirs.
            if accel::pressed(ctx, "<Control>f") {
                self.run(Command::Find, shell);
            } else if escape(ctx) {
                self.run(Command::Escape, shell);
            }
            return;
        }
        // Ctrl+C arrives as a copy, not as keys.
        if matches!(&self.content, Content::Pdf(pdf) if pdf.has_selection()) {
            let copied = ctx.input_mut(|i| {
                let had = i.events.iter().any(|e| matches!(e, ui::Event::Copy));
                i.events.retain(|e| !matches!(e, ui::Event::Copy));
                had
            });
            if copied {
                self.run(Command::Copy, shell);
            }
        }
        if matches!(self.content, Content::Pdf(_)) {
            for (key, command) in [
                (Key::PageDown, Command::PageDown),
                (Key::PageUp, Command::PageUp),
            ] {
                if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key)) {
                    self.run(command, shell);
                }
            }
        }
        if let Some(command) = accel::first(ctx, KEYS) {
            self.run(command, shell);
        }
    }
}

impl Screen for Vista {
    fn ui(&mut self, ui: &mut Ui, shell: &mut Shell) {
        while let Ok(done) = self.receive.try_recv() {
            self.done(done);
        }
        let ctx = ui.ctx().clone();
        self.keys(&ctx, shell);
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        if !dropped.is_empty() {
            self.confirm(Then::Open(dropped), shell);
        }
        self.turn_slides();
        self.draw(ui, shell);
    }

    fn open(&mut self, arguments: &[String], shell: &mut Shell) {
        let paths: Vec<PathBuf> = arguments.iter().map(PathBuf::from).collect();
        self.confirm(Then::Open(paths), shell);
    }

    fn reply(&mut self, reply: Reply, shell: &mut Shell) {
        match (reply, self.asked.take()) {
            (Reply::Files(files), Some(Asked::Open)) => {
                if !files.is_empty() {
                    self.confirm(Then::Open(files), shell);
                }
            }
            (Reply::Files(files), Some(Asked::SaveAs(then))) => {
                if let Some(dest) = files.into_iter().next() {
                    self.save_copy(dest, then, shell);
                }
            }
            (Reply::Files(files), Some(Asked::Insert)) => {
                let Some(file) = files.into_iter().next() else {
                    return;
                };
                let generation = self.generation;
                let (send, ctx) = (self.send.clone(), self.ctx.clone());
                (self.spawn)(Box::new(move || {
                    let read = std::fs::read(file).map_err(|e| e.to_string());
                    let _ = send.send(Done::Inserted(generation, read));
                    ctx.request_repaint();
                }));
            }
            (Reply::Files(files), Some(Asked::SaveTrim(cut, exact))) => {
                if let Some(dest) = files.into_iter().next() {
                    self.trim(dest, cut, exact);
                }
            }
            (Reply::Failed(_, error), _) => {
                self.dialogs.notice(tr("Something went wrong"), error);
            }
            (_, asked) => self.asked = asked,
        }
    }

    fn close(&mut self, shell: &mut Shell) -> bool {
        if self.closing || !self.modified() {
            // A sound does not outlive the window.
            self.content = Content::Empty;
            return true;
        }
        self.confirm(Then::Close, shell);
        false
    }

    fn title(&self) -> String {
        match &self.playlist {
            Some(_) => self.meta.name.clone(),
            None => tr("Preview").to_string(),
        }
    }
}

impl Vista {
    /// Asks where the trimmed copy of the video showing goes.
    fn ask_trim(&mut self, shell: &mut Shell) {
        let Some(path) = self.path() else {
            return;
        };
        let Content::Media(player) = &self.content else {
            return;
        };
        let Some((cut, exact)) = player.trim.as_ref().and_then(|t| Some((t.cut()?, t.exact)))
        else {
            return;
        };
        shell.desktop.save_document(
            tr("Save trimmed copy…"),
            &trim::suggested_name(&path),
            path.parent(),
        );
        self.asked = Some(Asked::SaveTrim(cut, exact));
    }

    /// Cuts the video showing into `dest`, on a thread.
    fn trim(&mut self, dest: PathBuf, cut: Cut, exact: bool) {
        let Some(input) = self.path() else {
            return;
        };
        let Content::Media(player) = &mut self.content else {
            return;
        };
        let Some(state) = &mut player.trim else {
            return;
        };
        state.saving = true;
        state.status = tr("Saving…").to_string();
        let method = if exact { Method::Exact } else { Method::Copy };
        let generation = self.generation;
        let (send, ctx) = (self.send.clone(), self.ctx.clone());
        (self.spawn)(Box::new(move || {
            let result = trim::run(&input, &dest, &cut, method);
            let _ = send.send(Done::Trimmed(generation, name_of(&dest), result));
            ctx.request_repaint();
        }));
    }
}

fn trim_complaint(error: TrimError) -> String {
    match error {
        TrimError::NoFfmpeg => tr("Trimming needs ffmpeg, which is not installed.").to_string(),
        TrimError::SameFile => {
            tr("Choose another name: a copy can't replace the original.").to_string()
        }
        TrimError::Failed(why) => format!("{}: {why}", tr("The video could not be trimmed")),
    }
}

/// Reads what is needed to show the file at `path`.
fn read(path: &Path) -> (Meta, What) {
    let mut meta = Meta {
        name: name_of(path),
        ..Meta::default()
    };
    let card = |note| What::Card {
        note: Some(note),
        items: None,
    };
    let info = gio::File::for_path(path).query_info(
        "standard::content-type,standard::display-name,standard::size,standard::type,time::modified",
        gio::FileQueryInfoFlags::NONE,
        gio::Cancellable::NONE,
    );
    let Ok(info) = info else {
        return (meta, card("This file could not be read."));
    };
    meta.name = info.display_name().to_string();
    meta.mime = info
        .content_type()
        .map(|s| s.to_string())
        .unwrap_or_default();
    meta.modified = Some(info.attribute_uint64("time::modified"))
        .filter(|t| *t > 0)
        .and_then(|t| i64::try_from(t).ok());
    let is_dir = info.file_type() == gio::FileType::Directory;
    if !is_dir {
        meta.size = Some(info.size().max(0) as u64);
    }
    let mut kind = classify(&meta.mime, is_dir);
    if kind == Kind::Other && vista_core::kind::may_be_text(&meta.mime) {
        kind = Kind::Text;
    }
    let what = match kind {
        Kind::Image => match pixels::open(path) {
            Ok(raster) => What::Picture(raster),
            Err(_) => card("Can't show this file"),
        },
        Kind::Pdf => What::Pdf,
        Kind::Video => What::Video,
        Kind::Audio => What::Audio,
        Kind::Text => match core_text::read(path) {
            Ok(Some(preview)) => What::Text {
                text: preview.text,
                truncated: preview.truncated,
            },
            Ok(None) => card("There is no preview for this kind of file."),
            Err(_) => card("This file could not be read."),
        },
        Kind::Folder => What::Card {
            note: Some("Folder"),
            items: Some(std::fs::read_dir(path).map_or(0, |d| d.take(100_000).count())),
        },
        Kind::Other => card("There is no preview for this kind of file."),
    };
    (meta, what)
}

fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.to_string_lossy().into_owned(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// A time as the person's locale writes it.
pub fn when(unix: i64) -> Option<String> {
    let time = glib::DateTime::from_unix_local(unix).ok()?;
    time.format("%x %X").ok().map(|t| t.to_string())
}

/// A folder with `~` for the home folder.
fn tidy(folder: &Path) -> String {
    match folder.strip_prefix(glib::home_dir()) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => folder.display().to_string(),
    }
}

/// Whether a file is a picture, going by its name.
fn is_picture(path: &Path) -> bool {
    let (mime, _) = gio::content_type_guess(Some(path), None::<&[u8]>);
    classify(&mime, false) == Kind::Image
}
