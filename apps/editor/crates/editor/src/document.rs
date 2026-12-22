//! One open file: its text, its find bar, its status line and its tab.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::time::SystemTime;

use editor_core::{LineEnding, LoadError};
use ndl::gtk::{self, gdk, gio, glib};
use nodalia_gtk as ndl;
use sourceview5 as sv;
use sv::prelude::*;

use crate::i18n::tr;
use crate::search::Search;

/// Above this much text the highlighter is left off: it would make typing sluggish.
const HIGHLIGHT_LIMIT: usize = 5 * 1024 * 1024;
/// The font sizes zoom steps through, in points; the CSS has a class for each.
pub const SIZES: [u32; 13] = [8, 9, 10, 11, 12, 13, 14, 16, 18, 20, 24, 28, 32];
pub const DEFAULT_SIZE: usize = 3;

/// What is known about the file behind the text.
struct Doc {
    path: Option<PathBuf>,
    ending: LineEnding,
    bom: bool,
    /// When the file was last read or written by this tab.
    modified: Option<SystemTime>,
}

enum Saved {
    /// Someone else changed the file since it was read.
    Conflict,
    Done(Option<SystemTime>),
    Failed(String),
}

/// Told when a tab's name, folder or unsaved state changes.
pub type Changed = Rc<dyn Fn(&Rc<Document>)>;

pub struct Document {
    /// What the window's stack shows.
    pub page: gtk::Box,
    /// The tab in the strip, its name and its close button.
    pub chip: gtk::Box,
    pub choose: gtk::Button,
    pub close: gtk::Button,
    label: gtk::Label,
    window: ndl::ApplicationWindow,
    pub buffer: sv::Buffer,
    pub view: sv::View,
    position: gtk::Label,
    language: gtk::Label,
    ending: gtk::Label,
    pub search: Rc<Search>,
    doc: RefCell<Doc>,
    /// The file being read, until it has been.
    target: RefCell<Option<PathBuf>>,
    /// Which empty file this is: 1 for "Untitled", 2 for "Untitled 2"…
    number: usize,
    untitled: String,
    on_changed: Changed,
    /// Counts loads, so that a slow one that was overtaken is dropped.
    generation: Cell<u64>,
    loading: Cell<bool>,
    saving: Cell<bool>,
    /// Counts edits, to know whether the text changed while it was being saved.
    edits: Cell<u64>,
    size: Cell<usize>,
    me: Weak<Document>,
}

impl Document {
    pub fn new(
        window: &ndl::ApplicationWindow,
        number: usize,
        size: usize,
        on_changed: Changed,
    ) -> Rc<Self> {
        let untitled = if number == 1 {
            tr("Untitled").to_string()
        } else {
            format!("{} {number}", tr("Untitled"))
        };
        let buffer = sv::Buffer::new(None);
        let view = sv::View::with_buffer(&buffer);
        let search = Search::new(&buffer, &view);

        view.add_css_class("editor-view");
        view.add_css_class(&format!("zoom-{}", SIZES[size]));
        view.set_monospace(true);
        view.set_show_line_numbers(true);
        view.set_highlight_current_line(true);
        view.set_auto_indent(true);
        view.set_indent_on_tab(true);
        view.set_smart_backspace(true);
        view.set_smart_home_end(sv::SmartHomeEndType::Before);
        view.set_tab_width(4);
        view.set_left_margin(10);
        view.set_right_margin(10);
        view.set_top_margin(6);
        view.set_bottom_margin(6);
        view.set_wrap_mode(gtk::WrapMode::WordChar);
        buffer.set_highlight_matching_brackets(true);
        let scroll = gtk::ScrolledWindow::new();
        scroll.set_child(Some(&view));
        scroll.set_hexpand(true);
        scroll.set_vexpand(true);

        let position = gtk::Label::new(None);
        let language = gtk::Label::new(None);
        let ending = gtk::Label::new(None);
        let status = gtk::Box::new(gtk::Orientation::Horizontal, 18);
        status.add_css_class("editor-status");
        position.set_xalign(0.0);
        position.set_hexpand(true);
        status.append(&position);
        status.append(&ending);
        status.append(&language);

        let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
        page.append(&search.bar);
        page.append(&scroll);
        page.append(&status);

        let label = gtk::Label::new(None);
        label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        label.set_max_width_chars(24);
        let choose = gtk::Button::new();
        choose.set_child(Some(&label));
        choose.add_css_class("flat");
        let close = gtk::Button::from_icon_name("window-close-symbolic");
        close.add_css_class("flat");
        close.add_css_class("circular");
        close.set_tooltip_text(Some(tr("Close tab")));
        close.set_valign(gtk::Align::Center);
        let chip = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        chip.add_css_class("editor-tab");
        chip.append(&choose);
        chip.append(&close);

        let this = Rc::new_cyclic(|me| Self {
            page,
            chip,
            choose,
            close,
            label,
            window: window.clone(),
            buffer,
            view,
            position,
            language,
            ending,
            search,
            doc: RefCell::new(Doc {
                path: None,
                ending: LineEnding::Lf,
                bom: false,
                modified: None,
            }),
            target: RefCell::new(None),
            number,
            untitled,
            on_changed,
            generation: Cell::new(0),
            loading: Cell::new(false),
            saving: Cell::new(false),
            edits: Cell::new(0),
            size: Cell::new(size),
            me: me.clone(),
        });
        this.signals();
        this.apply_scheme();
        this.refresh_tab();
        this.refresh_position();
        this.refresh_language();
        this
    }

    fn weak(&self) -> Weak<Self> {
        self.me.clone()
    }

    /// The name, folder or saved state changed: redraw the tab and tell the window.
    fn changed(&self) {
        self.refresh_tab();
        if let Some(me) = self.me.upgrade() {
            (self.on_changed)(&me);
        }
    }

    // ----- what the tab is showing ----------------------------------------------------------

    /// The file this tab is for, also while it is still being read.
    pub fn file(&self) -> Option<PathBuf> {
        let path = self.doc.borrow().path.clone();
        path.or_else(|| self.target.borrow().clone())
    }

    /// The number of the empty file it holds, if it holds one.
    pub fn number(&self) -> Option<usize> {
        self.file().is_none().then_some(self.number)
    }

    /// A tab nothing has been done to: a new file can take its place.
    pub fn is_pristine(&self) -> bool {
        self.doc.borrow().path.is_none()
            && !self.loading.get()
            && !self.buffer.is_modified()
            && self.buffer.char_count() == 0
    }

    pub fn name(&self) -> String {
        match self.file() {
            Some(path) => path.file_name().map_or_else(
                || path.to_string_lossy().into_owned(),
                |n| n.to_string_lossy().into_owned(),
            ),
            None => self.untitled.clone(),
        }
    }

    /// The name, with a mark while there are changes to save.
    pub fn shown_name(&self) -> String {
        let name = self.name();
        if self.buffer.is_modified() {
            format!("● {name}")
        } else {
            name
        }
    }

    /// The folder the file is in, `~` for the home folder.
    pub fn folder_shown(&self) -> String {
        self.folder().as_deref().map(tidy).unwrap_or_default()
    }

    pub fn folder(&self) -> Option<PathBuf> {
        self.file()
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
    }

    fn refresh_tab(&self) {
        self.label.set_text(&self.shown_name());
        self.chip.set_tooltip_text(
            self.file()
                .map(|p| tidy(&p))
                .as_deref()
                .or(Some(self.untitled.as_str())),
        );
    }

    /// Prints the text as it is, in a fixed-width font.
    pub fn print(&self) {
        let (start, end) = self.buffer.bounds();
        let text = self.buffer.text(&start, &end, false);
        nodalix_ui::print_text(
            &self.window,
            tr,
            &self.name(),
            glib::markup_escape_text(&text).to_string(),
            true,
        );
    }

    pub fn zoom(&self, to: usize) {
        self.view
            .remove_css_class(&format!("zoom-{}", SIZES[self.size.get()]));
        self.view.add_css_class(&format!("zoom-{}", SIZES[to]));
        self.size.set(to);
    }

    pub fn apply_scheme(&self) {
        let name = if ndl::StyleManager::default().is_dark() {
            "Adwaita-dark"
        } else {
            "Adwaita"
        };
        self.buffer
            .set_style_scheme(sv::StyleSchemeManager::default().scheme(name).as_ref());
    }

    fn signals(self: &Rc<Self>) {
        let weak = self.weak();
        self.buffer.connect_modified_changed({
            let weak = weak.clone();
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.changed();
                }
            }
        });
        self.buffer.connect_changed({
            let weak = weak.clone();
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.edits.set(this.edits.get() + 1);
                }
            }
        });
        self.buffer.connect_cursor_position_notify({
            let weak = weak.clone();
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.refresh_position();
                }
            }
        });
        // Escape closes the find bar from the text too.
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed({
            let weak = weak.clone();
            move |_, key, _, _| match weak.upgrade() {
                Some(this) if key == gdk::Key::Escape && this.search.is_open() => {
                    this.search.close();
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        self.view.add_controller(keys);
    }

    // ----- opening -------------------------------------------------------------------------

    /// Reads `path` into this tab, and puts the cursor on `line` (counted from 1) if given.
    pub fn open_path(&self, path: PathBuf, line: Option<u32>) {
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        self.loading.set(true);
        *self.target.borrow_mut() = Some(path.clone());
        self.changed();
        let weak = self.weak();
        glib::spawn_future_local(async move {
            let read = path.clone();
            let result = gio::spawn_blocking(move || editor_core::load(&read)).await;
            let Some(this) = weak.upgrade() else { return };
            if this.generation.get() != generation {
                return;
            }
            this.loading.set(false);
            this.target.borrow_mut().take();
            match result {
                Ok(Ok(loaded)) => this.install(path, loaded, line),
                Ok(Err(error)) => {
                    this.changed();
                    this.load_failed(&path, &error);
                }
                Err(_) => {
                    this.changed();
                    this.load_failed(&path, &LoadError::Io(std::io::Error::other("failed")));
                }
            }
        });
    }

    fn install(&self, path: PathBuf, loaded: editor_core::Loaded, line: Option<u32>) {
        self.buffer.begin_irreversible_action();
        self.buffer
            .set_highlight_syntax(loaded.text.len() <= HIGHLIGHT_LIMIT);
        self.buffer.set_text(&loaded.text);
        self.buffer.end_irreversible_action();
        self.buffer.set_modified(false);
        *self.doc.borrow_mut() = Doc {
            path: Some(path),
            ending: loaded.ending,
            bom: loaded.bom,
            modified: loaded.modified,
        };
        self.guess_language();
        self.changed();
        self.buffer.place_cursor(&self.buffer.start_iter());
        match line {
            Some(n) => self.jump(n),
            None => self.refresh_position(),
        }
        self.view.grab_focus();
    }

    fn load_failed(&self, path: &Path, error: &LoadError) {
        let reason = match error {
            LoadError::TooBig(_) => tr("It is bigger than the editor can hold.").to_string(),
            LoadError::NotText => {
                tr("It is not text in UTF-8, so editing it here could damage it.").to_string()
            }
            LoadError::Io(e) => e.to_string(),
        };
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        self.notice(tr("Can't open this file"), &format!("“{name}”\n{reason}"));
    }

    // ----- going to a line -----------------------------------------------------------------

    /// Puts the cursor at the start of `line` (counted from 1) and shows it.
    pub fn jump(&self, line: u32) {
        let line = i32::try_from(line.saturating_sub(1)).unwrap_or(i32::MAX);
        let line = line.min(self.buffer.line_count() - 1);
        if let Some(at) = self.buffer.iter_at_line(line) {
            self.buffer.place_cursor(&at);
            self.view
                .scroll_to_mark(&self.buffer.get_insert(), 0.1, true, 0.0, 0.4);
        }
    }

    pub fn ask_line(&self) {
        let dialog = ndl::AlertDialog::new(Some(tr("Go to line")), None);
        let entry = gtk::Entry::new();
        entry.set_input_purpose(gtk::InputPurpose::Digits);
        entry.set_placeholder_text(Some(&format!("1 – {}", self.buffer.line_count())));
        dialog.set_extra_child(Some(&entry));
        dialog.add_response("cancel", tr("Cancel"));
        dialog.add_response("accept", tr("Go to line"));
        dialog.set_response_appearance("accept", ndl::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("accept"));
        dialog.set_close_response("cancel");
        // The alert's buttons only hold weak references to it: keep it until it is answered.
        let keep = Rc::new(RefCell::new(Some(dialog.clone())));
        entry.connect_activate({
            let keep = keep.clone();
            move |_| {
                // Let go of the slot first: answering empties it.
                let dialog = keep.borrow().clone();
                if let Some(dialog) = dialog {
                    dialog.activate_default();
                }
            }
        });
        let weak = self.weak();
        let typed = entry.clone();
        dialog.connect_response(None, move |_, id| {
            keep.borrow_mut().take();
            if id != "accept" {
                return;
            }
            if let (Some(this), Ok(line)) = (weak.upgrade(), typed.text().trim().parse::<u32>()) {
                this.jump(line);
                this.view.grab_focus();
            }
        });
        dialog.present(Some(&self.window));
        entry.grab_focus();
    }

    // ----- saving --------------------------------------------------------------------------

    /// Saves, then runs `done`. Does nothing more if saving fails or is turned down.
    pub fn save(&self, done: Option<Box<dyn FnOnce()>>) {
        let path = self.doc.borrow().path.clone();
        if self.loading.get() {
            return;
        }
        match path {
            Some(path) => self.write(path, false, done),
            None => self.save_as(done),
        }
    }

    pub fn save_as(&self, done: Option<Box<dyn FnOnce()>>) {
        if self.loading.get() {
            return;
        }
        let dialog = gtk::FileDialog::new();
        dialog.set_title(tr("Save as…"));
        dialog.set_initial_name(Some(&self.name()));
        if let Some(folder) = self.folder() {
            dialog.set_initial_folder(Some(&gio::File::for_path(folder)));
        }
        let weak = self.weak();
        dialog.save(Some(&self.window), gio::Cancellable::NONE, move |result| {
            let (Some(this), Ok(file)) = (weak.upgrade(), result) else {
                return;
            };
            if let Some(path) = file.path() {
                // The dialog has already asked about replacing a file that is there.
                this.write(path, true, done);
            }
        });
    }

    fn write(&self, path: PathBuf, force: bool, done: Option<Box<dyn FnOnce()>>) {
        if self.saving.replace(true) {
            return;
        }
        let (start, end) = self.buffer.bounds();
        let text = self.buffer.text(&start, &end, false).to_string();
        let (ending, bom, read_at) = {
            let doc = self.doc.borrow();
            (doc.ending, doc.bom, doc.modified)
        };
        let edits = self.edits.get();
        let weak = self.weak();
        glib::spawn_future_local(async move {
            let target = path.clone();
            let result = gio::spawn_blocking(move || {
                if !force && editor_core::changed_on_disk(&target, read_at) {
                    return Saved::Conflict;
                }
                match editor_core::save(&target, &editor_core::encode(&text, ending, bom)) {
                    Ok(time) => Saved::Done(time),
                    Err(e) => Saved::Failed(e.to_string()),
                }
            })
            .await;
            let Some(this) = weak.upgrade() else { return };
            this.saving.set(false);
            match result {
                Ok(Saved::Done(time)) => {
                    let renamed = this.doc.borrow().path.as_deref() != Some(path.as_path());
                    {
                        let mut doc = this.doc.borrow_mut();
                        doc.path = Some(path);
                        doc.modified = time;
                    }
                    // Typing went on while it was being saved: that part is not saved yet.
                    if this.edits.get() == edits {
                        this.buffer.set_modified(false);
                    }
                    if renamed {
                        this.guess_language();
                    }
                    this.changed();
                    if let Some(done) = done {
                        done();
                    }
                }
                Ok(Saved::Conflict) => this.ask_overwrite(path, done),
                Ok(Saved::Failed(reason)) => {
                    this.notice(tr("Can't save this file"), &reason);
                }
                Err(_) => this.notice(tr("Can't save this file"), ""),
            }
        });
    }

    fn ask_overwrite(&self, path: PathBuf, done: Option<Box<dyn FnOnce()>>) {
        let dialog = ndl::AlertDialog::new(
            Some(tr("The file changed on disk")),
            Some(tr(
                "Another program changed it after it was opened here. Saving replaces what it wrote.",
            )),
        );
        dialog.add_response("cancel", tr("Cancel"));
        dialog.add_response("save-as", tr("Save as…"));
        dialog.add_response("overwrite", tr("Overwrite"));
        dialog.set_response_appearance("overwrite", ndl::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        let keep = Rc::new(RefCell::new(Some(dialog.clone())));
        let weak = self.weak();
        let done = RefCell::new(done);
        dialog.connect_response(None, move |_, id| {
            keep.borrow_mut().take();
            let Some(this) = weak.upgrade() else { return };
            let done = done.borrow_mut().take();
            match id {
                "overwrite" => this.write(path.clone(), true, done),
                "save-as" => this.save_as(done),
                _ => {}
            }
        });
        dialog.present(Some(&self.window));
    }

    fn refresh_position(&self) {
        let at = self.buffer.iter_at_mark(&self.buffer.get_insert());
        let column = self.view.visual_column(&at) + 1;
        self.position.set_text(&format!(
            "{} {}, {} {}",
            tr("Line"),
            at.line() + 1,
            tr("Column"),
            column
        ));
    }

    fn refresh_language(&self) {
        let name = self
            .buffer
            .language()
            .map_or_else(|| tr("Plain text").to_string(), |l| l.name().to_string());
        self.language.set_text(&name);
        let tabs = self.buffer.language().is_some_and(|l| l.id() == "makefile");
        self.view.set_insert_spaces_instead_of_tabs(!tabs);
        let doc = self.doc.borrow();
        self.ending.set_text(&format!(
            "UTF-8{} · {}",
            if doc.bom { " BOM" } else { "" },
            doc.ending.label()
        ));
    }

    fn guess_language(&self) {
        let path = self.doc.borrow().path.clone();
        let language = path.as_deref().and_then(|p| {
            let name = p.file_name()?.to_string_lossy().into_owned();
            let (mime, _) = gio::content_type_guess(Some(p), None::<&[u8]>);
            sv::LanguageManager::default().guess_language(Some(&name), Some(&mime))
        });
        self.buffer.set_language(language.as_ref());
        self.refresh_language();
    }

    fn notice(&self, heading: &'static str, body: &str) {
        nodalix_ui::notice(&self.window, tr, heading, body);
    }
}

/// A folder as the title shows it: `~` for the home folder.
fn tidy(path: &Path) -> String {
    let text = path.to_string_lossy().into_owned();
    match std::env::var("HOME") {
        Ok(home) if !home.is_empty() => match text.strip_prefix(&home) {
            Some("") => "~".to_string(),
            Some(rest) if rest.starts_with('/') => format!("~{rest}"),
            _ => text,
        },
        _ => text,
    }
}
