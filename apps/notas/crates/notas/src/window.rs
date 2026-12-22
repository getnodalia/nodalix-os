//! The window: notebooks, the list of notes and the note being written.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use ndl::gtk::{self, gio, glib, prelude::*};
use nodalia_gtk as ndl;

use nodalix_ui::{action, background, Debounce, Settings};
use notas_core::store::{self, Note, Open, Saved};
use notas_core::{change, markdown};

use crate::i18n::tr;
use crate::{text, ICON};

/// Which notes the list shows.
#[derive(Clone, PartialEq, Eq)]
enum Shelf {
    All,
    Folder(String),
}

/// What a row of the list shows.
#[derive(Clone, PartialEq)]
struct Row {
    path: PathBuf,
    title: String,
    meta: String,
    pinned: bool,
}

fn note_rows() -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let title = gtk::Label::new(None);
        title.set_xalign(0.0);
        title.set_hexpand(true);
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        title.add_css_class("heading");
        let pin = gtk::Image::from_icon_name("view-pin-symbolic");
        pin.update_property(&[gtk::accessible::Property::Label(tr("Pinned"))]);
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        top.append(&title);
        top.append(&pin);
        let meta = gtk::Label::new(None);
        meta.set_xalign(0.0);
        meta.set_ellipsize(gtk::pango::EllipsizeMode::End);
        meta.set_width_chars(1);
        meta.add_css_class("notes-meta");
        let lines = gtk::Box::new(gtk::Orientation::Vertical, 2);
        lines.append(&top);
        lines.append(&meta);
        item.set_child(Some(&lines));
    });
    factory.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let (Some(row), Some(lines)) = (
            item.item().and_downcast::<glib::BoxedAnyObject>(),
            item.child(),
        ) else {
            return;
        };
        let row = row.borrow::<Row>();
        let (Some(top), Some(meta)) = (
            lines.first_child(),
            lines.last_child().and_downcast::<gtk::Label>(),
        ) else {
            return;
        };
        if let Some(title) = top.first_child().and_downcast::<gtk::Label>() {
            title.set_text(&row.title);
        }
        if let Some(pin) = top.last_child() {
            pin.set_visible(row.pinned);
        }
        meta.set_text(&row.meta);
    });
    factory
}

pub struct Window {
    window: ndl::ApplicationWindow,
    settings: Settings,
    root: RefCell<PathBuf>,
    folders: RefCell<Vec<String>>,
    notes: RefCell<Vec<Note>>,
    shelf: RefCell<Shelf>,
    /// The note in the editor.
    open: RefCell<Option<Open>>,
    shelves: gtk::ListBox,
    /// The notes listed: only the rows in view are made, so thousands of notes stay quick.
    list: gtk::ListView,
    rows: gio::ListStore,
    selection: gtk::SingleSelection,
    /// The paths behind the rows of the list, in the same order.
    search: gtk::SearchEntry,
    view: gtk::TextView,
    pages: gtk::Stack,
    title: ndl::WindowTitle,
    save: Debounce,
    rescan: Debounce,
    monitors: RefCell<Vec<gio::FileMonitor>>,
    /// Set while the window itself changes widgets whose changes it listens to.
    building: Cell<bool>,
    /// Files named before the folder had been read.
    waiting: RefCell<Option<PathBuf>>,
    scanned: Cell<bool>,
}

impl nodalix_ui::AppWindow for Window {
    fn window(&self) -> &ndl::ApplicationWindow {
        &self.window
    }

    fn open(self: Rc<Self>, arguments: &[String]) {
        let path = arguments
            .first()
            .and_then(|a| gio::File::for_commandline_arg(a).path());
        if let Some(path) = path {
            if self.scanned.get() {
                self.edit(&path);
            } else {
                *self.waiting.borrow_mut() = Some(path);
            }
        }
    }
}

/// The notes folder when none has been chosen: the one there is, in either language, else one
/// named in the person's.
fn default_root() -> PathBuf {
    let documents = glib::user_special_dir(glib::UserDirectory::Documents)
        .filter(|d| *d != glib::home_dir())
        .unwrap_or_else(|| glib::home_dir().join("Documents"));
    let (first, second) = if nodalix_ui::spanish() {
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

/// Today's notes show their time, older ones their date.
fn when(note: &Note) -> String {
    let seconds = note
        .modified
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
    let (Ok(then), Ok(now)) = (
        glib::DateTime::from_unix_local(seconds),
        glib::DateTime::now_local(),
    ) else {
        return String::new();
    };
    if then.ymd() == now.ymd() {
        nodalix_ui::format_time((then.hour() * 60 + then.minute()) as u16)
    } else {
        nodalix_ui::dates::short_date((then.year(), then.month(), then.day_of_month()))
    }
}

impl Window {
    pub fn new(app: &gtk::Application) -> Rc<Self> {
        let window = ndl::ApplicationWindow::new(app);
        window.set_title(Some(tr("Notes")));
        window.set_default_size(1040, 680);
        window.set_size_request(640, 360);
        window.set_icon_name(Some(ICON));
        let settings = Settings::open("notes");
        let root = settings
            .text("folder")
            .map_or_else(default_root, PathBuf::from);
        let this = Rc::new(Self {
            window,
            settings,
            root: RefCell::new(root),
            folders: RefCell::new(Vec::new()),
            notes: RefCell::new(Vec::new()),
            shelf: RefCell::new(Shelf::All),
            open: RefCell::new(None),
            shelves: gtk::ListBox::new(),
            list: gtk::ListView::new(None::<gtk::NoSelection>, None::<gtk::ListItemFactory>),
            rows: gio::ListStore::new::<glib::BoxedAnyObject>(),
            selection: gtk::SingleSelection::new(None::<gio::ListStore>),
            search: gtk::SearchEntry::new(),
            view: text::new(),
            pages: gtk::Stack::builder()
                .transition_type(gtk::StackTransitionType::Crossfade)
                .transition_duration(160)
                .build(),
            title: ndl::WindowTitle::new(tr("Notes"), ""),
            save: Debounce::default(),
            rescan: Debounce::default(),
            monitors: RefCell::new(Vec::new()),
            building: Cell::new(false),
            waiting: RefCell::new(None),
            scanned: Cell::new(false),
        });
        this.build();
        this.scan();
        this
    }

    fn build(self: &Rc<Self>) {
        let header = ndl::HeaderBar::new();
        header.set_title_widget(Some(&self.title));
        let new = nodalix_ui::icon_button("list-add-symbolic", tr("New note"));
        new.set_action_name(Some("win.new"));
        header.pack_start(&new);
        let menu = nodalix_ui::menu_button(&[
            &[
                (tr("Pin or unpin"), "win.pin", "view-pin-symbolic"),
                (tr("Checklist"), "win.checklist", "object-select-symbolic"),
                (tr("Move to…"), "win.move", "folder-symbolic"),
            ],
            &[
                (tr("New folder"), "win.new-folder", "folder-new-symbolic"),
                (
                    tr("Choose the notes folder…"),
                    "win.choose",
                    "folder-open-symbolic",
                ),
                (tr("Print…"), "win.print", "printer-symbolic"),
                (tr("Show in folder"), "win.reveal", "folder-symbolic"),
                (tr("Refresh"), "win.refresh", "view-refresh-symbolic"),
            ],
            &[
                (
                    tr("Keyboard shortcuts"),
                    "win.shortcuts",
                    "input-keyboard-symbolic",
                ),
                (tr("About"), "win.about", "help-about-symbolic"),
            ],
        ]);
        header.pack_end(&menu);
        let delete = nodalix_ui::icon_button("user-trash-symbolic", tr("Delete note"));
        delete.set_action_name(Some("win.delete"));
        header.pack_end(&delete);

        self.shelves.add_css_class("navigation-sidebar");
        let weak = Rc::downgrade(self);
        self.shelves.connect_row_selected(move |_, row| {
            let (Some(this), Some(row)) = (weak.upgrade(), row) else {
                return;
            };
            if this.building.get() {
                return;
            }
            let name = row.widget_name();
            *this.shelf.borrow_mut() = match name.strip_prefix("folder:") {
                Some(folder) => Shelf::Folder(folder.to_string()),
                None => Shelf::All,
            };
            this.show_list();
        });
        let shelves = gtk::ScrolledWindow::new();
        shelves.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        shelves.set_child(Some(&self.shelves));
        shelves.set_size_request(200, -1);
        shelves.set_hexpand(false);
        shelves.add_css_class("notes-folders");

        self.search.set_placeholder_text(Some(tr("Search notes")));
        self.search.add_css_class("notes-search");
        let weak = Rc::downgrade(self);
        self.search.connect_search_changed(move |_| {
            if let Some(this) = weak.upgrade() {
                this.show_list();
            }
        });
        self.list.add_css_class("notes-list");
        self.selection.set_autoselect(false);
        self.selection.set_can_unselect(true);
        self.selection.set_model(Some(&self.rows));
        self.list.set_model(Some(&self.selection));
        self.list.set_factory(Some(&note_rows()));
        let weak = Rc::downgrade(self);
        self.selection
            .connect_selected_item_notify(move |selection| {
                let Some(this) = weak.upgrade() else { return };
                if this.building.get() {
                    return;
                }
                if let Some(path) = this.listed(selection.selected()) {
                    this.edit(&path);
                }
            });
        let scroll = gtk::ScrolledWindow::new();
        scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroll.set_vexpand(true);
        scroll.set_child(Some(&self.list));
        let middle = gtk::Box::new(gtk::Orientation::Vertical, 0);
        middle.add_css_class("notes-list-pane");
        middle.set_size_request(270, -1);
        middle.append(&self.search);
        middle.append(&scroll);

        let empty = ndl::StatusPage::builder()
            .icon_name("document-edit-symbolic")
            .description(tr("Choose a note, or write a new one."))
            .build();
        let writing = gtk::ScrolledWindow::new();
        writing.set_child(Some(&self.view));
        self.pages.add_named(&empty, Some("empty"));
        self.pages.add_named(&writing, Some("note"));
        self.pages.set_hexpand(true);
        let weak = Rc::downgrade(self);
        self.view.buffer().connect_changed(move |_| {
            let Some(this) = weak.upgrade() else { return };
            if this.building.get() {
                return;
            }
            let weak = weak.clone();
            this.save.call(700, move || {
                if let Some(this) = weak.upgrade() {
                    this.flush();
                }
            });
        });
        let focus = gtk::EventControllerFocus::new();
        let weak = Rc::downgrade(self);
        focus.connect_leave(move |_| {
            if let Some(this) = weak.upgrade() {
                this.flush();
            }
        });
        self.view.add_controller(focus);
        let weak = Rc::downgrade(self);
        self.view.connect_map(move |view| {
            if weak.upgrade().is_some() {
                text::recolor(view);
            }
        });
        let weak = Rc::downgrade(self);
        ndl::StyleManager::default().connect_dark_notify(move |_| {
            if let Some(this) = weak.upgrade() {
                text::recolor(&this.view);
            }
        });

        let content = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        content.append(&shelves);
        content.append(&middle);
        content.append(&self.pages);
        let toolbar = ndl::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&content));
        self.window.set_content(Some(&toolbar));
        // Closing writes what is pending. This runs before `run` lets go of the window.
        let weak = Rc::downgrade(self);
        self.window.connect_close_request(move |_| {
            if let Some(this) = weak.upgrade() {
                if !this.leave() {
                    return glib::Propagation::Stop;
                }
            }
            glib::Propagation::Proceed
        });
        self.actions();
    }

    fn actions(self: &Rc<Self>) {
        action(&self.window, self, "new", |t| t.new_note());
        action(&self.window, self, "delete", |t| t.delete());
        action(&self.window, self, "pin", |t| t.pin());
        action(&self.window, self, "move", |t| t.move_note());
        action(&self.window, self, "checklist", |t| {
            if t.open.borrow().is_some() {
                text::checklist(&t.view);
            }
        });
        action(&self.window, self, "bold", |t| {
            if t.open.borrow().is_some() {
                text::wrap(&t.view, "**");
            }
        });
        action(&self.window, self, "italic", |t| {
            if t.open.borrow().is_some() {
                text::wrap(&t.view, "*");
            }
        });
        action(&self.window, self, "save", |t| t.flush());
        action(&self.window, self, "find", |t| {
            t.search.grab_focus();
        });
        action(&self.window, self, "new-folder", |t| t.new_folder());
        action(&self.window, self, "choose", |t| t.choose_root());
        action(&self.window, self, "reveal", |t| t.reveal());
        action(&self.window, self, "print", |t| t.print());
        action(&self.window, self, "refresh", |t| t.scan());
        action(&self.window, self, "shortcuts", |t| {
            crate::i18n::shortcuts(&t.window)
        });
        action(&self.window, self, "about", |t| {
            crate::i18n::about(&t.window)
        });
    }

    // ----- reading --------------------------------------------------------------------------

    fn scan(self: &Rc<Self>) {
        let root = self.root.borrow().clone();
        let weak = Rc::downgrade(self);
        let read = root.clone();
        background(
            move || {
                std::fs::create_dir_all(&read)?;
                store::scan(&read)
            },
            move |result| {
                let Some(this) = weak.upgrade() else { return };
                if *this.root.borrow() != root {
                    return;
                }
                match result {
                    Ok((folders, notes)) => this.scanned(folders, notes),
                    Err(error) => nodalix_ui::notice(
                        &this.window,
                        tr,
                        tr("Can't read the notes folder"),
                        &format!("{}\n{error}", root.display()),
                    ),
                }
            },
        );
    }

    fn scanned(self: &Rc<Self>, folders: Vec<String>, notes: Vec<Note>) {
        let changed_folders = *self.folders.borrow() != folders;
        *self.folders.borrow_mut() = folders;
        *self.notes.borrow_mut() = notes;
        if changed_folders || !self.scanned.get() {
            self.watch();
        }
        self.show_shelves();
        self.show_list();
        self.reload_if_changed();
        if !self.scanned.replace(true) {
            let waiting = self.waiting.borrow_mut().take();
            let first = waiting.or_else(|| self.listed(0));
            if let Some(path) = first {
                self.edit(&path);
            }
        }
    }

    /// Watches the folder and its notebooks for changes made elsewhere.
    fn watch(self: &Rc<Self>) {
        let root = self.root.borrow().clone();
        let folders = self.folders.borrow();
        let dirs = std::iter::once(root.clone()).chain(folders.iter().map(|f| root.join(f)));
        let monitors = dirs
            .filter_map(|dir| {
                let monitor = gio::File::for_path(dir)
                    .monitor_directory(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE)
                    .ok()?;
                let weak = Rc::downgrade(self);
                let rescan = self.rescan.clone();
                monitor.connect_changed(move |_, _, _, _| {
                    let weak = weak.clone();
                    rescan.call(500, move || {
                        if let Some(this) = weak.upgrade() {
                            this.scan();
                        }
                    });
                });
                Some(monitor)
            })
            .collect();
        *self.monitors.borrow_mut() = monitors;
    }

    /// A note that changed on disk and has nothing unsaved here is read again.
    fn reload_if_changed(&self) {
        let (path, saved) = match self.open.borrow().as_ref() {
            Some(open) => (open.path.clone(), open.saved.clone()),
            None => return,
        };
        if text::text_of(&self.view.buffer()) != saved {
            return;
        }
        match Open::read(path) {
            Ok(fresh) if fresh.saved != saved => self.install(fresh),
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => self.close_note(),
            Err(_) => {}
        }
    }

    // ----- showing --------------------------------------------------------------------------

    fn show_shelves(&self) {
        self.building.set(true);
        while let Some(row) = self.shelves.row_at_index(0) {
            self.shelves.remove(&row);
        }
        let shelf = self.shelf.borrow().clone();
        let folders = self.folders.borrow();
        let mut lines = vec![(Shelf::All, tr("All notes").to_string())];
        lines.extend(
            folders
                .iter()
                .map(|f| (Shelf::Folder(f.clone()), f.clone())),
        );
        let mut selected = None;
        for (which, name) in lines {
            let icon = gtk::Image::from_icon_name("folder-symbolic");
            let label = gtk::Label::new(Some(&name));
            label.set_xalign(0.0);
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            line.append(&icon);
            line.append(&label);
            let row = gtk::ListBoxRow::new();
            if let Shelf::Folder(folder) = &which {
                row.set_widget_name(&format!("folder:{folder}"));
            }
            row.set_child(Some(&line));
            self.shelves.append(&row);
            if which == shelf {
                selected = Some(row);
            }
        }
        match selected {
            Some(row) => self.shelves.select_row(Some(&row)),
            None => {
                *self.shelf.borrow_mut() = Shelf::All;
                self.shelves
                    .select_row(self.shelves.row_at_index(0).as_ref());
            }
        }
        self.building.set(false);
    }

    fn relative(&self, path: &Path) -> String {
        path.strip_prefix(&*self.root.borrow())
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned()
    }

    /// The note in row `position` of the list.
    fn listed(&self, position: u32) -> Option<PathBuf> {
        self.rows
            .item(position)
            .and_downcast::<glib::BoxedAnyObject>()
            .map(|item| item.borrow::<Row>().path.clone())
    }

    fn show_list(&self) {
        self.building.set(true);
        let shelf = self.shelf.borrow().clone();
        let query = self.search.text().to_string();
        let pinned = self.settings.list("pinned");
        let notes = self.notes.borrow();
        let mut shown: Vec<(bool, &Note)> = notes
            .iter()
            .filter(|n| match &shelf {
                Shelf::All => true,
                Shelf::Folder(folder) => n.folder == *folder,
            })
            .filter(|n| n.matches(&query))
            .map(|n| (pinned.contains(&self.relative(&n.path)), n))
            .collect();
        // Pinned ones first; each group keeps the newest first.
        shown.sort_by_key(|(pinned, _)| !*pinned);
        let rows: Vec<Row> = shown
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
        let before: Vec<Row> = (0..self.rows.n_items())
            .filter_map(|i| self.rows.item(i).and_downcast::<glib::BoxedAnyObject>())
            .map(|item| item.borrow::<Row>().clone())
            .collect();
        if let Some((at, gone, added)) = change::between(&before, &rows) {
            let added: Vec<glib::BoxedAnyObject> = rows[added]
                .iter()
                .cloned()
                .map(glib::BoxedAnyObject::new)
                .collect();
            self.rows.splice(at as u32, gone as u32, &added);
        }
        let current = self.open.borrow().as_ref().map(|o| o.path.clone());
        let selected = current.and_then(|c| rows.iter().position(|r| r.path == c));
        self.selection
            .set_selected(selected.map_or(gtk::INVALID_LIST_POSITION, |i| i as u32));
        self.building.set(false);
    }

    fn refresh_title(&self) {
        let open = self.open.borrow();
        match open.as_ref() {
            Some(open) => {
                let name = open
                    .path
                    .file_stem()
                    .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
                self.title.set_title(&name);
                let folder = open.path.parent().filter(|p| **p != *self.root.borrow());
                let folder = folder
                    .and_then(Path::file_name)
                    .map_or_else(String::new, |f| f.to_string_lossy().into_owned());
                self.title.set_subtitle(&folder);
                self.window.set_title(Some(&name));
            }
            None => {
                self.title.set_title(tr("Notes"));
                self.title.set_subtitle("");
                self.window.set_title(Some(tr("Notes")));
            }
        }
    }

    // ----- writing --------------------------------------------------------------------------

    /// Writes what is in the editor, if it changed.
    fn flush(&self) {
        let new_text = text::text_of(&self.view.buffer());
        let (before, result) = {
            let mut open = self.open.borrow_mut();
            let Some(open) = open.as_mut() else { return };
            if open.saved == new_text {
                return;
            }
            let before = open.path.clone();
            let result = open.save(&new_text, tr("conflict"));
            (before, (result, open.path.clone()))
        };
        let (result, after) = result;
        match result {
            Ok(saved) => {
                if before != after && saved == Saved::Written {
                    self.repin(&before, Some(&after));
                }
                if saved != Saved::Written {
                    nodalix_ui::notice(
                        &self.window,
                        tr,
                        tr("The note was also changed elsewhere"),
                        tr("That version stays as it was. Yours is now in a copy next to it."),
                    );
                }
                // The list shows the new title and time without waiting for the folder monitor.
                self.update_listed(&before, &after, &new_text);
                self.refresh_title();
            }
            Err(error) => nodalix_ui::notice(
                &self.window,
                tr,
                tr("Can't save the note"),
                &format!("{}\n{error}", after.display()),
            ),
        }
    }

    fn update_listed(&self, before: &Path, after: &Path, new_text: &str) {
        if let Some(note) = self
            .notes
            .borrow_mut()
            .iter_mut()
            .find(|n| n.path == before)
        {
            note.path = after.to_path_buf();
            if let Some(title) = store::title_of(new_text) {
                note.title = title.to_string();
            }
        }
        self.show_list();
    }

    /// Before leaving the open note: save it, or drop it if nothing was ever written in it.
    /// `false` when it could not be saved, and must stay.
    fn leave(&self) -> bool {
        self.flush();
        let Some(open) = self.open.borrow().clone() else {
            return true;
        };
        let new_text = text::text_of(&self.view.buffer());
        if open.saved != new_text {
            return false;
        }
        if new_text.is_empty() && std::fs::metadata(&open.path).is_ok_and(|m| m.len() == 0) {
            // An empty file holds nothing to lose.
            if std::fs::remove_file(&open.path).is_ok() {
                self.notes.borrow_mut().retain(|n| n.path != open.path);
            }
        }
        true
    }

    fn install(&self, open: Open) {
        self.building.set(true);
        let buffer = self.view.buffer();
        buffer.begin_irreversible_action();
        buffer.set_text(&open.saved);
        buffer.end_irreversible_action();
        buffer.place_cursor(&buffer.start_iter());
        self.building.set(false);
        *self.open.borrow_mut() = Some(open);
        self.pages.set_visible_child_name("note");
        self.refresh_title();
    }

    fn close_note(&self) {
        *self.open.borrow_mut() = None;
        self.building.set(true);
        self.view.buffer().set_text("");
        self.building.set(false);
        self.pages.set_visible_child_name("empty");
        self.refresh_title();
    }

    fn edit(&self, path: &Path) {
        if self.open.borrow().as_ref().is_some_and(|o| o.path == path) {
            return;
        }
        if !self.leave() {
            return;
        }
        match Open::read(path.to_path_buf()) {
            Ok(open) => {
                self.install(open);
                self.show_list();
            }
            Err(error) => {
                self.close_note();
                nodalix_ui::notice(
                    &self.window,
                    tr,
                    tr("Can't open this note"),
                    &format!("{}\n{error}", path.display()),
                );
            }
        }
    }

    fn shelf_dir(&self) -> PathBuf {
        let root = self.root.borrow().clone();
        match &*self.shelf.borrow() {
            Shelf::All => root,
            Shelf::Folder(folder) => root.join(folder),
        }
    }

    fn new_note(self: &Rc<Self>) {
        if !self.leave() {
            return;
        }
        *self.open.borrow_mut() = None;
        match Open::create(&self.shelf_dir(), tr("New note")) {
            Ok(open) => {
                self.search.set_text("");
                self.install(open);
                self.view.grab_focus();
                self.scan();
            }
            Err(error) => nodalix_ui::notice(
                &self.window,
                tr,
                tr("Can't save the note"),
                &error.to_string(),
            ),
        }
    }

    /// Keeps the pin of a note that changed its path, or drops it.
    fn repin(&self, before: &Path, after: Option<&Path>) {
        let before = self.relative(before);
        let mut pinned = self.settings.list("pinned");
        if let Some(at) = pinned.iter().position(|p| *p == before) {
            match after {
                Some(after) => pinned[at] = self.relative(after),
                None => {
                    pinned.remove(at);
                }
            }
            self.settings.set_list("pinned", &pinned);
        }
    }

    fn pin(&self) {
        self.flush();
        let Some(path) = self.open.borrow().as_ref().map(|o| o.path.clone()) else {
            return;
        };
        let relative = self.relative(&path);
        let mut pinned = self.settings.list("pinned");
        match pinned.iter().position(|p| *p == relative) {
            Some(at) => {
                pinned.remove(at);
            }
            None => pinned.push(relative),
        }
        self.settings.set_list("pinned", &pinned);
        self.show_list();
    }

    fn delete(self: &Rc<Self>) {
        self.flush();
        let Some(path) = self.open.borrow().as_ref().map(|o| o.path.clone()) else {
            return;
        };
        let file = gio::File::for_path(&path);
        match file.trash(gio::Cancellable::NONE) {
            Ok(()) => self.forget(&path),
            // Some cloud folders have no trash: ask before deleting for good.
            Err(_) => {
                let weak = Rc::downgrade(self);
                nodalix_ui::confirm(
                    &self.window,
                    tr("Delete this note for good?"),
                    tr("This folder has no trash, so it cannot be brought back."),
                    tr("Cancel"),
                    tr("Delete"),
                    move || {
                        let Some(this) = weak.upgrade() else { return };
                        match std::fs::remove_file(&path) {
                            Ok(()) => this.forget(&path),
                            Err(error) => nodalix_ui::notice(
                                &this.window,
                                tr,
                                tr("Can't delete the note"),
                                &error.to_string(),
                            ),
                        }
                    },
                );
            }
        }
    }

    fn forget(self: &Rc<Self>, path: &Path) {
        self.repin(path, None);
        self.notes.borrow_mut().retain(|n| n.path != path);
        if self.open.borrow().as_ref().is_some_and(|o| o.path == path) {
            self.close_note();
        }
        self.show_list();
        self.scan();
    }

    fn new_folder(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        nodalix_ui::ask_text(
            &self.window,
            tr("New folder"),
            "",
            tr("Cancel"),
            tr("Create"),
            None,
            move |name| {
                let Some(this) = weak.upgrade() else { return };
                let root = this.root.borrow().clone();
                match store::create_folder(&root, &name) {
                    Ok(path) => {
                        if let Some(folder) = path.file_name() {
                            *this.shelf.borrow_mut() =
                                Shelf::Folder(folder.to_string_lossy().into_owned());
                        }
                        this.scan();
                    }
                    Err(error) => nodalix_ui::notice(
                        &this.window,
                        tr,
                        tr("Can't create the folder"),
                        &error.to_string(),
                    ),
                }
            },
        );
    }

    fn move_note(self: &Rc<Self>) {
        if self.open.borrow().is_none() {
            return;
        }
        let folders = self.folders.borrow().clone();
        let mut names = vec![tr("No folder")];
        names.extend(folders.iter().map(String::as_str));
        let picker = gtk::DropDown::from_strings(&names);
        let dialog = ndl::AlertDialog::new(Some(tr("Move to…")), None);
        dialog.set_extra_child(Some(&picker));
        dialog.add_response("cancel", tr("Cancel"));
        dialog.add_response("accept", tr("Move"));
        dialog.set_response_appearance("accept", ndl::ResponseAppearance::Suggested);
        dialog.set_close_response("cancel");
        let keep = RefCell::new(Some(dialog.clone()));
        let weak = Rc::downgrade(self);
        dialog.connect_response(None, move |_, id| {
            keep.borrow_mut().take();
            let Some(this) = weak.upgrade() else { return };
            if id != "accept" {
                return;
            }
            let folder = (picker.selected() as usize)
                .checked_sub(1)
                .and_then(|i| folders.get(i));
            let root = this.root.borrow().clone();
            this.move_to(&folder.map_or_else(|| root.clone(), |f| root.join(f)));
        });
        dialog.present(Some(&self.window));
    }

    fn move_to(self: &Rc<Self>, dir: &Path) {
        self.flush();
        let Some(path) = self.open.borrow().as_ref().map(|o| o.path.clone()) else {
            return;
        };
        if path.parent() == Some(dir) {
            return;
        }
        let name = path
            .file_stem()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        let to = store::free_path(dir, &name);
        match std::fs::rename(&path, &to) {
            Ok(()) => {
                self.repin(&path, Some(&to));
                if let Some(open) = self.open.borrow_mut().as_mut() {
                    open.path = to;
                }
                self.refresh_title();
                self.scan();
            }
            Err(error) => nodalix_ui::notice(
                &self.window,
                tr,
                tr("Can't move the note"),
                &error.to_string(),
            ),
        }
    }

    fn choose_root(self: &Rc<Self>) {
        let dialog = gtk::FileDialog::new();
        dialog.set_title(tr("Choose the notes folder…"));
        dialog.set_initial_folder(Some(&gio::File::for_path(&*self.root.borrow())));
        let weak = Rc::downgrade(self);
        dialog.select_folder(Some(&self.window), gio::Cancellable::NONE, move |result| {
            let (Some(this), Ok(folder)) = (weak.upgrade(), result) else {
                return;
            };
            let Some(path) = folder.path() else { return };
            if !this.leave() {
                return;
            }
            this.close_note();
            if let Some(text) = path.to_str() {
                this.settings.set_text("folder", text);
            }
            *this.root.borrow_mut() = path;
            *this.shelf.borrow_mut() = Shelf::All;
            this.scanned.set(false);
            this.scan();
        });
    }

    fn print(&self) {
        let title = match &*self.open.borrow() {
            Some(open) => open
                .path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned()),
            None => return,
        };
        let buffer = self.view.buffer();
        let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
        nodalix_ui::print_text(
            &self.window,
            tr,
            title.as_deref().unwrap_or("note"),
            markdown::printed(&text),
            false,
        );
    }

    fn reveal(&self) {
        let path = self
            .open
            .borrow()
            .as_ref()
            .map_or_else(|| self.root.borrow().clone(), |o| o.path.clone());
        let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(path)));
        let window = self.window.clone();
        launcher.open_containing_folder(
            Some(&self.window),
            gio::Cancellable::NONE,
            move |result| {
                if let Err(error) = result {
                    nodalix_ui::notice(&window, tr, tr("Show in folder"), error.message());
                }
            },
        );
    }
}
