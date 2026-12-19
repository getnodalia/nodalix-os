//! One editor window: one document, a find bar and a status line.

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
use crate::{prefs, ICON};

/// Above this much text the highlighter is left off: it would make typing sluggish.
const HIGHLIGHT_LIMIT: usize = 5 * 1024 * 1024;
/// The font sizes zoom steps through, in points; the CSS has a class for each.
const SIZES: [u32; 13] = [8, 9, 10, 11, 12, 13, 14, 16, 18, 20, 24, 28, 32];
const DEFAULT_SIZE: usize = 3;

/// Asks the app to open files, each in its own window; an empty list means a new empty window.
pub type Opener = Rc<dyn Fn(Vec<PathBuf>)>;

/// What is known about the file behind the text.
struct Doc {
    path: Option<PathBuf>,
    ending: LineEnding,
    bom: bool,
    /// When the file was last read or written by this window.
    modified: Option<SystemTime>,
}

enum Saved {
    /// Someone else changed the file since it was read.
    Conflict,
    Done(Option<SystemTime>),
    Failed(String),
}

pub struct EditorWindow {
    pub window: ndl::ApplicationWindow,
    buffer: sv::Buffer,
    view: sv::View,
    title: ndl::WindowTitle,
    position: gtk::Label,
    language: gtk::Label,
    ending: gtk::Label,
    search: Rc<Search>,
    doc: RefCell<Doc>,
    untitled: String,
    open: Opener,
    /// Set once closing has been decided, so that the window really closes.
    closing: Cell<bool>,
    /// Counts loads, so that a slow one that was overtaken is dropped.
    generation: Cell<u64>,
    loading: Cell<bool>,
    saving: Cell<bool>,
    /// Counts edits, to know whether the text changed while it was being saved.
    edits: Cell<u64>,
    size: Cell<usize>,
}

impl EditorWindow {
    pub fn new(app: &gtk::Application, untitled: String, open: Opener) -> Rc<Self> {
        let window = ndl::ApplicationWindow::new(app);
        window.set_title(Some(&untitled));
        window.set_default_size(900, 680);
        window.set_size_request(420, 300);
        window.set_icon_name(Some(ICON));

        let buffer = sv::Buffer::new(None);
        let view = sv::View::with_buffer(&buffer);
        let search = Search::new(&buffer, &view);
        let this = Rc::new(Self {
            window,
            buffer,
            view,
            title: ndl::WindowTitle::new(&untitled, ""),
            position: gtk::Label::new(None),
            language: gtk::Label::new(None),
            ending: gtk::Label::new(None),
            search,
            doc: RefCell::new(Doc {
                path: None,
                ending: LineEnding::Lf,
                bom: false,
                modified: None,
            }),
            untitled,
            open,
            closing: Cell::new(false),
            generation: Cell::new(0),
            loading: Cell::new(false),
            saving: Cell::new(false),
            edits: Cell::new(0),
            size: Cell::new(DEFAULT_SIZE),
        });
        this.build();
        this
    }

    fn weak(self: &Rc<Self>) -> Weak<Self> {
        Rc::downgrade(self)
    }

    // ----- what the window is showing ------------------------------------------------------

    pub fn path(&self) -> Option<PathBuf> {
        self.doc.borrow().path.clone()
    }

    /// A window nothing has been done to: a new file can take its place.
    pub fn is_pristine(&self) -> bool {
        self.doc.borrow().path.is_none()
            && !self.loading.get()
            && !self.buffer.is_modified()
            && self.buffer.char_count() == 0
    }

    fn name(&self) -> String {
        match &self.doc.borrow().path {
            Some(path) => path.file_name().map_or_else(
                || path.to_string_lossy().into_owned(),
                |n| n.to_string_lossy().into_owned(),
            ),
            None => self.untitled.clone(),
        }
    }

    fn refresh_title(&self) {
        let name = self.name();
        let dirty = self.buffer.is_modified();
        let shown = if dirty { format!("● {name}") } else { name };
        self.window.set_title(Some(&shown));
        self.title.set_title(&shown);
        let folder = self
            .doc
            .borrow()
            .path
            .as_deref()
            .and_then(Path::parent)
            .map(tidy)
            .unwrap_or_default();
        self.title.set_subtitle(&folder);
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

    fn apply_scheme(&self) {
        let name = if ndl::StyleManager::default().is_dark() {
            "Adwaita-dark"
        } else {
            "Adwaita"
        };
        self.buffer
            .set_style_scheme(sv::StyleSchemeManager::default().scheme(name).as_ref());
    }

    // ----- building ------------------------------------------------------------------------

    fn build(self: &Rc<Self>) {
        let header = ndl::HeaderBar::new();
        let open = gtk::Button::with_label(tr("Open"));
        open.set_action_name(Some("win.open"));
        header.pack_start(&open);
        let save = gtk::Button::with_label(tr("Save"));
        save.set_action_name(Some("win.save"));
        header.pack_start(&save);
        header.set_title_widget(Some(&self.title));

        let menu_button = gtk::MenuButton::new();
        menu_button.set_icon_name("open-menu-symbolic");
        let menu = gio::Menu::new();
        let file = gio::Menu::new();
        file.append_item(&ndl::menu_item(
            tr("New window"),
            "win.new-window",
            "window-new-symbolic",
        ));
        file.append_item(&ndl::menu_item(
            tr("Save as…"),
            "win.save-as",
            "document-save-as-symbolic",
        ));
        menu.append_section(None, &file);
        let edit = gio::Menu::new();
        edit.append_item(&ndl::menu_item(
            tr("Find"),
            "win.find",
            "edit-find-symbolic",
        ));
        edit.append_item(&ndl::menu_item(
            tr("Find and replace"),
            "win.replace",
            "edit-find-replace-symbolic",
        ));
        edit.append_item(&ndl::menu_item(
            tr("Go to line"),
            "win.goto",
            "go-jump-symbolic",
        ));
        menu.append_section(None, &edit);
        let view = gio::Menu::new();
        view.append(Some(tr("Wrap lines")), Some("win.wrap"));
        view.append(Some(tr("Line numbers")), Some("win.line-numbers"));
        view.append_item(&ndl::menu_item(
            tr("Zoom in"),
            "win.zoom-in",
            "zoom-in-symbolic",
        ));
        view.append_item(&ndl::menu_item(
            tr("Zoom out"),
            "win.zoom-out",
            "zoom-out-symbolic",
        ));
        view.append_item(&ndl::menu_item(
            tr("Actual size"),
            "win.zoom-reset",
            "zoom-original-symbolic",
        ));
        menu.append_section(None, &view);
        let app = gio::Menu::new();
        app.append_item(&ndl::menu_item(
            tr("Keyboard shortcuts"),
            "win.shortcuts",
            "input-keyboard-symbolic",
        ));
        app.append_item(&ndl::menu_item(
            tr("About"),
            "win.about",
            "help-about-symbolic",
        ));
        menu.append_section(None, &app);
        let popover = gtk::PopoverMenu::from_model(Some(&menu));
        ndl::menu_rows(&popover);
        menu_button.set_popover(Some(&popover));
        header.pack_end(&menu_button);
        let find = gtk::ToggleButton::new();
        find.set_icon_name("edit-find-symbolic");
        find.set_tooltip_text(Some(tr("Find")));
        find.set_action_name(Some("win.find"));
        header.pack_end(&find);

        // The text.
        let view = &self.view;
        view.add_css_class("editor-view");
        view.add_css_class(&format!("zoom-{}", SIZES[DEFAULT_SIZE]));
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
        self.buffer.set_highlight_matching_brackets(true);
        self.apply_scheme();
        let scroll = gtk::ScrolledWindow::new();
        scroll.set_child(Some(view));
        scroll.set_hexpand(true);
        scroll.set_vexpand(true);

        // The status line.
        let status = gtk::Box::new(gtk::Orientation::Horizontal, 18);
        status.add_css_class("editor-status");
        self.position.set_xalign(0.0);
        self.position.set_hexpand(true);
        status.append(&self.position);
        status.append(&self.ending);
        status.append(&self.language);

        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(&self.search.bar);
        content.append(&scroll);
        content.append(&status);
        let toolbar = ndl::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&content));
        self.window.set_content(Some(&toolbar));

        self.actions();
        self.signals();
        self.drop_target();
        self.refresh_title();
        self.refresh_position();
        self.refresh_language();
        view.grab_focus();
    }

    fn signals(self: &Rc<Self>) {
        let weak = self.weak();
        self.buffer.connect_modified_changed({
            let weak = weak.clone();
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.refresh_title();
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
        ndl::StyleManager::default().connect_dark_notify({
            let weak = weak.clone();
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.apply_scheme();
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

        self.window.connect_close_request({
            let weak = weak.clone();
            move |_| {
                let Some(this) = weak.upgrade() else {
                    return glib::Propagation::Proceed;
                };
                if this.closing.get() || !this.buffer.is_modified() {
                    return glib::Propagation::Proceed;
                }
                this.ask_before_closing();
                glib::Propagation::Stop
            }
        });
    }

    fn action(self: &Rc<Self>, name: &str, run: impl Fn(&Rc<Self>) + 'static) {
        let action = gio::SimpleAction::new(name, None);
        let weak = self.weak();
        action.connect_activate(move |_, _| {
            if let Some(this) = weak.upgrade() {
                run(&this);
            }
        });
        self.window.add_action(&action);
    }

    fn toggle(self: &Rc<Self>, name: &str, on: bool, run: impl Fn(&Rc<Self>, bool) + 'static) {
        let action = gio::SimpleAction::new_stateful(name, None, &on.to_variant());
        let weak = self.weak();
        action.connect_activate(move |action, _| {
            let on = !action
                .state()
                .and_then(|s| s.get::<bool>())
                .unwrap_or(false);
            action.set_state(&on.to_variant());
            if let Some(this) = weak.upgrade() {
                run(&this, on);
            }
        });
        self.window.add_action(&action);
    }

    fn actions(self: &Rc<Self>) {
        self.action("open", |t| t.choose());
        self.action("save", |t| t.save(None));
        self.action("save-as", |t| t.save_as(None));
        self.action("new-window", |t| (t.open)(Vec::new()));
        self.action("replace", |t| t.search.show(true));
        self.action("goto", |t| t.ask_line());
        self.action("find-next", |t| t.search.step(true, false));
        self.action("find-previous", |t| t.search.step(false, false));
        self.action("zoom-in", |t| t.zoom(t.size.get() + 1));
        self.action("zoom-out", |t| t.zoom(t.size.get().saturating_sub(1)));
        self.action("zoom-reset", |t| t.zoom(DEFAULT_SIZE));
        self.action("shortcuts", |t| prefs::shortcuts(&t.window));
        self.action("about", |t| prefs::about(&t.window));
        // The find button toggles the bar; Ctrl+F opens it.
        let find = gio::SimpleAction::new_stateful("find", None, &false.to_variant());
        let weak = self.weak();
        find.connect_activate(move |_, _| {
            if let Some(this) = weak.upgrade() {
                if this.search.is_open() {
                    this.search.close();
                } else {
                    this.search.show(false);
                }
            }
        });
        self.window.add_action(&find);
        self.search.bar.connect_search_mode_enabled_notify({
            let window = self.window.clone();
            move |bar| {
                if let Some(action) = window
                    .lookup_action("find")
                    .and_then(|a| a.downcast::<gio::SimpleAction>().ok())
                {
                    action.set_state(&bar.is_search_mode().to_variant());
                }
            }
        });
        self.toggle("wrap", true, |t, on| {
            t.view.set_wrap_mode(if on {
                gtk::WrapMode::WordChar
            } else {
                gtk::WrapMode::None
            });
        });
        self.toggle("line-numbers", true, |t, on| {
            t.view.set_show_line_numbers(on);
        });
    }

    fn zoom(&self, to: usize) {
        let to = to.min(SIZES.len() - 1);
        self.view
            .remove_css_class(&format!("zoom-{}", SIZES[self.size.get()]));
        self.view.add_css_class(&format!("zoom-{}", SIZES[to]));
        self.size.set(to);
    }

    fn drop_target(self: &Rc<Self>) {
        let target = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        let weak = self.weak();
        target.connect_drop(move |_, value, _, _| {
            let (Some(this), Ok(list)) = (weak.upgrade(), value.get::<gdk::FileList>()) else {
                return false;
            };
            let paths: Vec<PathBuf> = list.files().iter().filter_map(gio::File::path).collect();
            if paths.is_empty() {
                return false;
            }
            (this.open)(paths);
            true
        });
        self.view.add_controller(target);
    }

    // ----- opening -------------------------------------------------------------------------

    fn choose(self: &Rc<Self>) {
        let dialog = gtk::FileDialog::new();
        dialog.set_title(tr("Open…"));
        if let Some(folder) = self.folder() {
            dialog.set_initial_folder(Some(&gio::File::for_path(folder)));
        }
        let weak = self.weak();
        dialog.open_multiple(Some(&self.window), gio::Cancellable::NONE, move |result| {
            let (Some(this), Ok(files)) = (weak.upgrade(), result) else {
                return;
            };
            let paths: Vec<PathBuf> = files
                .iter::<gio::File>()
                .flatten()
                .filter_map(|f| f.path())
                .collect();
            if !paths.is_empty() {
                (this.open)(paths);
            }
        });
    }

    fn folder(&self) -> Option<PathBuf> {
        self.doc
            .borrow()
            .path
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
    }

    /// Reads `path` into this window, and puts the cursor on `line` (counted from 1) if given.
    pub fn open_path(self: &Rc<Self>, path: PathBuf, line: Option<u32>) {
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        self.loading.set(true);
        let weak = self.weak();
        glib::spawn_future_local(async move {
            let read = path.clone();
            let result = gio::spawn_blocking(move || editor_core::load(&read)).await;
            let Some(this) = weak.upgrade() else { return };
            if this.generation.get() != generation {
                return;
            }
            this.loading.set(false);
            match result {
                Ok(Ok(loaded)) => this.install(path, loaded, line),
                Ok(Err(error)) => this.load_failed(&path, &error),
                Err(_) => this.load_failed(&path, &LoadError::Io(std::io::Error::other("failed"))),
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
        self.refresh_title();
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

    fn ask_line(self: &Rc<Self>) {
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
    fn save(self: &Rc<Self>, done: Option<Box<dyn FnOnce()>>) {
        let path = self.doc.borrow().path.clone();
        match path {
            Some(path) => self.write(path, false, done),
            None => self.save_as(done),
        }
    }

    fn save_as(self: &Rc<Self>, done: Option<Box<dyn FnOnce()>>) {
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

    fn write(self: &Rc<Self>, path: PathBuf, force: bool, done: Option<Box<dyn FnOnce()>>) {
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
                    this.refresh_title();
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

    fn ask_overwrite(self: &Rc<Self>, path: PathBuf, done: Option<Box<dyn FnOnce()>>) {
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

    fn ask_before_closing(self: &Rc<Self>) {
        let body = format!(
            "“{}”\n{}",
            self.name(),
            tr("Your changes will be lost if you close without saving.")
        );
        let dialog = ndl::AlertDialog::new(Some(tr("Save changes?")), Some(&body));
        dialog.add_response("cancel", tr("Cancel"));
        dialog.add_response("discard", tr("Discard"));
        dialog.add_response("save", tr("Save"));
        dialog.set_response_appearance("discard", ndl::ResponseAppearance::Destructive);
        dialog.set_response_appearance("save", ndl::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("save"));
        dialog.set_close_response("cancel");
        let keep = Rc::new(RefCell::new(Some(dialog.clone())));
        let weak = self.weak();
        dialog.connect_response(None, move |_, id| {
            keep.borrow_mut().take();
            let Some(this) = weak.upgrade() else { return };
            match id {
                "discard" => this.close_now(),
                "save" => {
                    let weak = this.weak();
                    this.save(Some(Box::new(move || {
                        if let Some(this) = weak.upgrade() {
                            this.close_now();
                        }
                    })));
                }
                _ => {}
            }
        });
        dialog.present(Some(&self.window));
    }

    fn close_now(&self) {
        self.closing.set(true);
        self.window.close();
    }

    fn notice(&self, heading: &'static str, body: &str) {
        let dialog = ndl::AlertDialog::new(Some(heading), Some(body));
        dialog.add_response("ok", tr("OK"));
        dialog.set_close_response("ok");
        let keep = Rc::new(RefCell::new(Some(dialog.clone())));
        dialog.connect_response(None, move |_, _| {
            keep.borrow_mut().take();
        });
        dialog.present(Some(&self.window));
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
