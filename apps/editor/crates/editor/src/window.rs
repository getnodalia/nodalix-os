//! One editor window: its tabs, one file in each, under a single header and menu.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use editor_core::tabs;
use ndl::gtk::{self, gdk, gio, glib};
use nodalia_gtk as ndl;
use sourceview5::prelude::*;

use crate::document::{Document, DEFAULT_SIZE, SIZES};
use crate::i18n::tr;
use crate::{prefs, ICON};

/// What a window asks of the app.
pub struct App {
    /// A new, empty window.
    pub new_window: Rc<dyn Fn()>,
    /// The number for the next empty file ("Untitled", "Untitled 2"…).
    pub number: Rc<dyn Fn() -> usize>,
    /// The files that are open changed.
    pub changed: Rc<dyn Fn()>,
}

pub struct EditorWindow {
    pub window: ndl::ApplicationWindow,
    title: ndl::WindowTitle,
    strip: gtk::Box,
    /// The strip of tabs shows only when there is more than one.
    strip_bar: gtk::Revealer,
    stack: gtk::Stack,
    documents: RefCell<Vec<Rc<Document>>>,
    active: Cell<usize>,
    /// Files of tabs closed in this window, the last one last.
    closed: RefCell<Vec<PathBuf>>,
    size: Cell<usize>,
    wrap: Cell<bool>,
    line_numbers: Cell<bool>,
    app: App,
    /// The files that were open when the window closed, for the next start.
    left: RefCell<Vec<PathBuf>>,
    me: Weak<EditorWindow>,
}

impl EditorWindow {
    pub fn new(application: &gtk::Application, app: App) -> Rc<Self> {
        let window = ndl::ApplicationWindow::new(application);
        window.set_default_size(900, 680);
        window.set_size_request(420, 300);
        window.set_icon_name(Some(ICON));

        let strip = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        strip.add_css_class("editor-tabs");
        let stack = gtk::Stack::new();
        stack.set_vexpand(true);
        let this = Rc::new_cyclic(|me| Self {
            window,
            title: ndl::WindowTitle::new("", ""),
            strip,
            strip_bar: gtk::Revealer::new(),
            stack,
            documents: RefCell::new(Vec::new()),
            active: Cell::new(0),
            closed: RefCell::new(Vec::new()),
            size: Cell::new(DEFAULT_SIZE),
            wrap: Cell::new(true),
            line_numbers: Cell::new(true),
            app,
            left: RefCell::new(Vec::new()),
            me: me.clone(),
        });
        this.build();
        this.new_tab();
        this
    }

    // ----- tabs -----------------------------------------------------------------------------

    fn documents(&self) -> Vec<Rc<Document>> {
        self.documents.borrow().clone()
    }

    pub fn current(&self) -> Option<Rc<Document>> {
        self.documents.borrow().get(self.active.get()).cloned()
    }

    fn position_of(&self, document: &Rc<Document>) -> Option<usize> {
        self.documents
            .borrow()
            .iter()
            .position(|d| Rc::ptr_eq(d, document))
    }

    /// Adds an empty tab after the others and shows it.
    pub fn new_tab(&self) -> Rc<Document> {
        let weak = self.me.clone();
        let document = Document::new(
            &self.window,
            (self.app.number)(),
            self.size.get(),
            Rc::new(move |document| {
                if let Some(this) = weak.upgrade() {
                    this.document_changed(document);
                }
            }),
        );
        document.view.set_wrap_mode(wrap_mode(self.wrap.get()));
        document.view.set_show_line_numbers(self.line_numbers.get());
        for (button, close) in [(&document.choose, false), (&document.close, true)] {
            let (weak, held) = (self.me.clone(), Rc::downgrade(&document));
            button.connect_clicked(move |_| {
                if let (Some(this), Some(document)) = (weak.upgrade(), held.upgrade()) {
                    if close {
                        this.close_tab(&document);
                    } else {
                        this.show(&document);
                    }
                }
            });
        }
        self.drop_target(&document);
        let weak = self.me.clone();
        document
            .search
            .bar
            .connect_search_mode_enabled_notify(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.sync_find_action();
                }
            });
        self.stack.add_child(&document.page);
        self.strip.append(&document.chip);
        self.documents.borrow_mut().push(document.clone());
        self.show(&document);
        document
    }

    pub fn show(&self, document: &Rc<Document>) {
        let Some(at) = self.position_of(document) else {
            return;
        };
        self.active.set(at);
        for other in self.documents() {
            if Rc::ptr_eq(&other, document) {
                other.chip.add_css_class("active");
            } else {
                other.chip.remove_css_class("active");
            }
        }
        self.stack.set_visible_child(&document.page);
        self.strip_bar
            .set_reveal_child(self.documents.borrow().len() > 1);
        self.refresh_title();
        self.sync_find_action();
        document.view.grab_focus();
    }

    fn document_changed(&self, document: &Rc<Document>) {
        if self.current().is_some_and(|c| Rc::ptr_eq(&c, document)) {
            self.refresh_title();
        }
        (self.app.changed)();
    }

    fn refresh_title(&self) {
        let Some(document) = self.current() else {
            return;
        };
        self.window.set_title(Some(&document.shown_name()));
        self.title.set_title(&document.shown_name());
        self.title.set_subtitle(&document.folder_shown());
    }

    /// Takes a tab out, asking first if it has changes to save.
    fn close_tab(&self, document: &Rc<Document>) {
        if !document.buffer.is_modified() {
            self.drop_tab(document);
            return;
        }
        self.show(document);
        let (weak, held) = (self.me.clone(), Rc::downgrade(document));
        self.ask_unsaved(document, move |keep| {
            let (Some(this), Some(document)) = (weak.upgrade(), held.upgrade()) else {
                return;
            };
            if keep {
                let (weak, held) = (Rc::downgrade(&this), Rc::downgrade(&document));
                document.save(Some(Box::new(move || {
                    if let (Some(this), Some(document)) = (weak.upgrade(), held.upgrade()) {
                        this.drop_tab(&document);
                    }
                })));
            } else {
                this.drop_tab(&document);
            }
        });
    }

    /// Takes a tab out. The window goes with its last one.
    fn drop_tab(&self, document: &Rc<Document>) {
        let Some(at) = self.position_of(document) else {
            return;
        };
        if let Some(path) = document.file() {
            self.closed.borrow_mut().push(path);
        }
        let count = self.documents.borrow().len();
        let Some(next) = tabs::after_close(count, self.active.get(), at) else {
            // The tab goes with the window: take it out first so that it is not remembered.
            self.documents.borrow_mut().clear();
            self.window.close();
            return;
        };
        self.documents.borrow_mut().remove(at);
        self.strip.remove(&document.chip);
        self.stack.remove(&document.page);
        let next = self.documents.borrow()[next].clone();
        self.show(&next);
        (self.app.changed)();
    }

    fn reopen(&self) {
        let path = self.closed.borrow_mut().pop();
        if let Some(path) = path {
            self.open(path, None);
        }
    }

    fn step(&self, by: isize) {
        let count = self.documents.borrow().len();
        self.go(tabs::step(count, self.active.get(), by));
    }

    fn go(&self, at: usize) {
        let document = self.documents.borrow().get(at).cloned();
        if let Some(document) = document {
            self.show(&document);
        }
    }

    // ----- files ----------------------------------------------------------------------------

    /// Shows the tab that has `path`, if there is one, and goes to `line` in it.
    pub fn show_path(&self, path: &std::path::Path, line: Option<u32>) -> bool {
        let found = self
            .documents()
            .into_iter()
            .find(|d| d.file().as_deref() == Some(path));
        let Some(document) = found else { return false };
        self.show(&document);
        if let Some(line) = line {
            document.jump(line);
        }
        true
    }

    /// Opens `path` in an unused tab, or a new one.
    pub fn open(&self, path: PathBuf, line: Option<u32>) {
        if self.show_path(&path, line) {
            return;
        }
        let document = self
            .documents()
            .into_iter()
            .find(|d| d.is_pristine())
            .unwrap_or_else(|| self.new_tab());
        self.show(&document);
        document.open_path(path, line);
    }

    /// The numbers of the empty files open here.
    pub fn numbers(&self) -> Vec<usize> {
        self.documents().iter().filter_map(|d| d.number()).collect()
    }

    /// What the command palette offers, with the open tabs to jump to.
    fn commands(&self) -> Vec<nodalix_ui::Command> {
        let mut commands: Vec<_> = COMMANDS
            .iter()
            .map(|(label, action)| nodalix_ui::Command::new(tr(label), *action))
            .collect();
        for (at, document) in self.documents().iter().take(9).enumerate() {
            commands.push(nodalix_ui::Command::new(
                format!("{}: {}", tr("Go to tab"), document.name()),
                format!("win.tab-{}", at + 1),
            ));
        }
        commands
    }

    /// The files open now; after closing, those that were.
    pub fn files(&self) -> Vec<PathBuf> {
        let open: Vec<PathBuf> = self.documents().iter().filter_map(|d| d.file()).collect();
        if self.documents.borrow().is_empty() {
            self.left.borrow().clone()
        } else {
            open
        }
    }

    fn choose_files(&self) {
        let dialog = gtk::FileDialog::new();
        dialog.set_title(tr("Open…"));
        if let Some(folder) = self.current().and_then(|d| d.folder()) {
            dialog.set_initial_folder(Some(&gio::File::for_path(folder)));
        }
        let weak = self.me.clone();
        dialog.open_multiple(Some(&self.window), gio::Cancellable::NONE, move |result| {
            let (Some(this), Ok(files)) = (weak.upgrade(), result) else {
                return;
            };
            for path in files.iter::<gio::File>().flatten().filter_map(|f| f.path()) {
                this.open(path, None);
            }
        });
    }

    fn drop_target(&self, document: &Rc<Document>) {
        let target = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        let weak = self.me.clone();
        target.connect_drop(move |_, value, _, _| {
            let (Some(this), Ok(list)) = (weak.upgrade(), value.get::<gdk::FileList>()) else {
                return false;
            };
            let paths: Vec<PathBuf> = list.files().iter().filter_map(gio::File::path).collect();
            let dropped = !paths.is_empty();
            for path in paths {
                this.open(path, None);
            }
            dropped
        });
        document.view.add_controller(target);
    }

    // ----- closing --------------------------------------------------------------------------

    /// Asks about `document`; `answer` is told whether to save it (`true`) or lose it. It is not
    /// called when the person cancels.
    fn ask_unsaved(&self, document: &Rc<Document>, answer: impl Fn(bool) + 'static) {
        nodalix_ui::ask_unsaved(
            &self.window,
            tr,
            &document.name(),
            tr("Your changes will be lost if you close without saving."),
            move |chosen| match chosen {
                nodalix_ui::Unsaved::Save => answer(true),
                nodalix_ui::Unsaved::Discard => answer(false),
                nodalix_ui::Unsaved::Cancel => {}
            },
        );
    }

    /// Whether the window may close now. If a file has changes, asks about it first and closes
    /// again once it is settled.
    fn may_close(&self) -> bool {
        let Some(document) = self
            .documents()
            .into_iter()
            .find(|d| d.buffer.is_modified())
        else {
            *self.left.borrow_mut() = self.files();
            return true;
        };
        self.show(&document);
        let (weak, held) = (self.me.clone(), Rc::downgrade(&document));
        self.ask_unsaved(&document, move |keep| {
            let (Some(this), Some(document)) = (weak.upgrade(), held.upgrade()) else {
                return;
            };
            if keep {
                let weak = Rc::downgrade(&this);
                document.save(Some(Box::new(move || {
                    if let Some(this) = weak.upgrade() {
                        this.window.close();
                    }
                })));
            } else {
                // Nothing left to save in it, and it stays to be reopened next time.
                document.buffer.set_modified(false);
                this.window.close();
            }
        });
        false
    }

    // ----- building -------------------------------------------------------------------------

    fn build(&self) {
        let header = ndl::HeaderBar::new();
        let open = gtk::Button::with_label(tr("Open"));
        open.set_action_name(Some("win.open"));
        header.pack_start(&open);
        let save = gtk::Button::with_label(tr("Save"));
        save.set_action_name(Some("win.save"));
        header.pack_start(&save);
        let add = nodalix_ui::icon_button("tab-new-symbolic", tr("New tab"));
        add.set_action_name(Some("win.new-tab"));
        header.pack_start(&add);
        header.set_title_widget(Some(&self.title));

        let menu_button = gtk::MenuButton::new();
        menu_button.set_icon_name("open-menu-symbolic");
        let popover = gtk::PopoverMenu::from_model(Some(&menu()));
        ndl::menu_rows(&popover);
        menu_button.set_popover(Some(&popover));
        header.pack_end(&menu_button);
        let find = gtk::ToggleButton::new();
        find.set_icon_name("edit-find-symbolic");
        find.set_tooltip_text(Some(tr("Find")));
        find.set_action_name(Some("win.find"));
        header.pack_end(&find);

        let scroller = gtk::ScrolledWindow::new();
        scroller.set_policy(gtk::PolicyType::External, gtk::PolicyType::Never);
        scroller.set_child(Some(&self.strip));
        self.strip_bar.set_child(Some(&scroller));

        let toolbar = ndl::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.add_top_bar(&self.strip_bar);
        toolbar.set_content(Some(&self.stack));
        self.window.set_content(Some(&toolbar));

        self.actions();

        let weak = self.me.clone();
        ndl::StyleManager::default().connect_dark_notify(move |_| {
            if let Some(this) = weak.upgrade() {
                for document in this.documents() {
                    document.apply_scheme();
                }
            }
        });
        let weak = self.me.clone();
        self.window
            .connect_close_request(move |_| match weak.upgrade() {
                Some(this) if !this.may_close() => glib::Propagation::Stop,
                _ => glib::Propagation::Proceed,
            });
    }

    fn action(&self, name: &str, run: impl Fn(&Rc<Self>) + 'static) {
        let action = gio::SimpleAction::new(name, None);
        let weak = self.me.clone();
        action.connect_activate(move |_, _| {
            if let Some(this) = weak.upgrade() {
                run(&this);
            }
        });
        self.window.add_action(&action);
    }

    /// An action on the file showing.
    fn on_current(&self, name: &str, run: impl Fn(&Rc<Document>) + 'static) {
        self.action(name, move |this| {
            if let Some(document) = this.current() {
                run(&document);
            }
        });
    }

    fn toggle(&self, name: &str, on: bool, run: impl Fn(&Rc<Self>, bool) + 'static) {
        let action = gio::SimpleAction::new_stateful(name, None, &on.to_variant());
        let weak = self.me.clone();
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

    fn actions(&self) {
        self.action("new-tab", |t| {
            t.new_tab();
        });
        self.action("close-tab", |t| {
            if let Some(document) = t.current() {
                t.close_tab(&document);
            }
        });
        self.action("reopen-tab", |t| t.reopen());
        self.action("next-tab", |t| t.step(1));
        self.action("previous-tab", |t| t.step(-1));
        for n in 1..=9usize {
            self.action(&format!("tab-{n}"), move |t| t.go(n - 1));
        }
        self.action("open", |t| t.choose_files());
        self.action("new-window", |t| (t.app.new_window)());
        self.on_current("save", |d| d.save(None));
        self.on_current("save-as", |d| d.save_as(None));
        self.on_current("replace", |d| d.search.show(true));
        self.on_current("goto", |d| d.ask_line());
        self.on_current("find-next", |d| d.search.step(true, false));
        self.on_current("find-previous", |d| d.search.step(false, false));
        self.action("zoom-in", |t| t.zoom(t.size.get() + 1));
        self.action("zoom-out", |t| t.zoom(t.size.get().saturating_sub(1)));
        self.action("zoom-reset", |t| t.zoom(DEFAULT_SIZE));
        self.action("palette", |t| {
            nodalix_ui::palette(&t.window, tr, t.commands());
        });
        self.action("print", |t| {
            if let Some(document) = t.current() {
                document.print();
            }
        });
        self.action("shortcuts", |t| prefs::shortcuts(&t.window));
        self.action("about", |t| prefs::about(&t.window));
        // The find button toggles the bar of the file showing; Ctrl+F opens it.
        let find = gio::SimpleAction::new_stateful("find", None, &false.to_variant());
        let weak = self.me.clone();
        find.connect_activate(move |_, _| {
            let Some(this) = weak.upgrade() else { return };
            if let Some(document) = this.current() {
                if document.search.is_open() {
                    document.search.close();
                } else {
                    document.search.show(false);
                }
                this.sync_find_action();
            }
        });
        self.window.add_action(&find);
        self.toggle("wrap", true, |t, on| {
            t.wrap.set(on);
            for document in t.documents() {
                document.view.set_wrap_mode(wrap_mode(on));
            }
        });
        self.toggle("line-numbers", true, |t, on| {
            t.line_numbers.set(on);
            for document in t.documents() {
                document.view.set_show_line_numbers(on);
            }
        });
    }

    /// The find button shows whether the file showing has its bar open.
    fn sync_find_action(&self) {
        let open = self.current().is_some_and(|d| d.search.is_open());
        if let Some(action) = self
            .window
            .lookup_action("find")
            .and_then(|a| a.downcast::<gio::SimpleAction>().ok())
        {
            action.set_state(&open.to_variant());
        }
    }

    fn zoom(&self, to: usize) {
        let to = to.min(SIZES.len() - 1);
        self.size.set(to);
        for document in self.documents() {
            document.zoom(to);
        }
    }
}

fn wrap_mode(on: bool) -> gtk::WrapMode {
    if on {
        gtk::WrapMode::WordChar
    } else {
        gtk::WrapMode::None
    }
}

/// The command palette's list: `(name, action)`.
pub const COMMANDS: &[(&str, &str)] = &[
    ("New tab", "win.new-tab"),
    ("New window", "win.new-window"),
    ("Open…", "win.open"),
    ("Save", "win.save"),
    ("Save as…", "win.save-as"),
    ("Print…", "win.print"),
    ("Close tab", "win.close-tab"),
    ("Reopen closed tab", "win.reopen-tab"),
    ("Next tab", "win.next-tab"),
    ("Previous tab", "win.previous-tab"),
    ("Find", "win.find"),
    ("Find and replace", "win.replace"),
    ("Next match", "win.find-next"),
    ("Previous match", "win.find-previous"),
    ("Go to line", "win.goto"),
    ("Wrap lines", "win.wrap"),
    ("Line numbers", "win.line-numbers"),
    ("Reopen files on start", "app.restore"),
    ("Zoom in", "win.zoom-in"),
    ("Zoom out", "win.zoom-out"),
    ("Actual size", "win.zoom-reset"),
    ("Keyboard shortcuts", "win.shortcuts"),
    ("About", "win.about"),
    ("Quit", "app.quit"),
];

fn menu() -> gio::Menu {
    let menu = gio::Menu::new();
    let section = |lines: &[(&str, &str, &str)]| {
        let section = gio::Menu::new();
        for (label, action, icon) in lines {
            section.append_item(&ndl::menu_item(label, action, icon));
        }
        section
    };
    menu.append_section(
        None,
        &section(&[
            (tr("New tab"), "win.new-tab", "tab-new-symbolic"),
            (tr("New window"), "win.new-window", "window-new-symbolic"),
            (
                tr("Reopen closed tab"),
                "win.reopen-tab",
                "edit-undo-symbolic",
            ),
            (tr("Save as…"), "win.save-as", "document-save-as-symbolic"),
            (tr("Print…"), "win.print", "printer-symbolic"),
        ]),
    );
    menu.append_section(
        None,
        &section(&[
            (tr("Find"), "win.find", "edit-find-symbolic"),
            (
                tr("Find and replace"),
                "win.replace",
                "edit-find-replace-symbolic",
            ),
            (tr("Go to line"), "win.goto", "go-jump-symbolic"),
        ]),
    );
    let view = gio::Menu::new();
    view.append(Some(tr("Wrap lines")), Some("win.wrap"));
    view.append(Some(tr("Line numbers")), Some("win.line-numbers"));
    view.append(Some(tr("Reopen files on start")), Some("app.restore"));
    for (label, action, icon) in [
        (tr("Zoom in"), "win.zoom-in", "zoom-in-symbolic"),
        (tr("Zoom out"), "win.zoom-out", "zoom-out-symbolic"),
        (
            tr("Actual size"),
            "win.zoom-reset",
            "zoom-original-symbolic",
        ),
    ] {
        view.append_item(&ndl::menu_item(label, action, icon));
    }
    menu.append_section(None, &view);
    menu.append_section(
        None,
        &section(&[
            (
                tr("Command palette"),
                "win.palette",
                "system-search-symbolic",
            ),
            (
                tr("Keyboard shortcuts"),
                "win.shortcuts",
                "input-keyboard-symbolic",
            ),
            (tr("About"), "win.about", "help-about-symbolic"),
        ]),
    );
    menu
}
