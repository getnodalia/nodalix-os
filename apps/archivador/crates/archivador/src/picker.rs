//! The file chooser's window: Archivador's own folders, places and views, with a bar below to
//! say which file, of what kind, and yes or no.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

use archivador_core::chooser::{self, Filter, LastFolders};
use archivador_core::entry::Entry;
use archivador_core::names;
use ndl::gtk::{self, gdk, gio, glib, prelude::*};
use nodalia_gtk as ndl;

use crate::browser::{Browser, Choosing, RECENT};
use crate::dialogs;
use crate::i18n::{fmt, tr};

thread_local! {
    /// The dialogs that are open: their widgets only hold weak references.
    static OPEN: RefCell<Vec<Rc<Picker>>> = const { RefCell::new(Vec::new()) };
}

/// What is being asked for.
pub enum Kind {
    Open { multiple: bool, directory: bool },
    Save { name: String },
    SaveFiles { names: Vec<String> },
}

/// A question the program adds to the dialog: a list to pick one from, or a yes or no when the
/// list is empty.
pub struct Choice {
    pub id: String,
    pub label: String,
    pub options: Vec<(String, String)>,
    pub initial: String,
}

pub struct Question {
    pub app_id: String,
    /// The window asking, as `wayland:…` or `x11:…`.
    pub parent: String,
    pub title: String,
    pub kind: Kind,
    pub accept_label: Option<String>,
    pub modal: bool,
    pub filters: Vec<Filter>,
    pub current_filter: Option<usize>,
    pub choices: Vec<Choice>,
    pub folder: Option<PathBuf>,
}

pub enum Answer {
    Chosen {
        paths: Vec<PathBuf>,
        choices: Vec<(String, String)>,
        /// Which of the question's filters was in use.
        filter: Option<usize>,
    },
    Cancelled,
    /// The program took the question back.
    Ended,
}

enum ChoiceWidget {
    Check(gtk::CheckButton),
    List(gtk::DropDown, Vec<String>),
}

type Done = Box<dyn FnOnce(Answer)>;

pub struct Picker {
    window: ndl::ApplicationWindow,
    browser: Rc<Browser>,
    app_id: String,
    kind: Kind,
    name: Option<gtk::Entry>,
    filter: Option<gtk::DropDown>,
    choices: Vec<(String, ChoiceWidget)>,
    accept: gtk::Button,
    done: RefCell<Option<Done>>,
}

fn last_folders_file() -> PathBuf {
    glib::user_config_dir()
        .join("nodalix")
        .join("archivador-chooser.json")
}

fn last_folders() -> LastFolders {
    std::fs::read_to_string(last_folders_file())
        .map(|t| LastFolders::parse(&t))
        .unwrap_or_default()
}

fn remember(app_id: &str, folder: &Path) {
    let mut last = last_folders();
    last.set(app_id, folder.to_path_buf());
    let file = last_folders_file();
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(file, last.to_text());
}

/// Whether to start in `folder`: a remote one is taken at its word, as reading it says if it is
/// not there.
fn usable(folder: &Path) -> bool {
    folder.is_absolute() && (crate::is_remote(folder) || folder.is_dir())
}

/// Whether the file is of this MIME type, going by its name.
fn is_a(name: &str, mime: &str) -> bool {
    let (kind, _) = gio::content_type_guess(Some(name), None::<&[u8]>);
    gio::content_type_is_a(&kind, mime)
}

pub fn present(
    app: &gtk::Application,
    question: Question,
    done: impl FnOnce(Answer) + 'static,
) -> Rc<Picker> {
    let Question {
        app_id,
        parent,
        title,
        kind,
        accept_label,
        modal,
        filters,
        current_filter,
        choices,
        folder,
    } = question;

    let title = if title.is_empty() {
        tr(match kind {
            Kind::Open {
                directory: true, ..
            } => "Select a folder",
            Kind::Open { multiple: true, .. } => "Open files",
            Kind::Open { .. } => "Open a file",
            Kind::Save { .. } => "Save a file",
            Kind::SaveFiles { .. } => "Save files",
        })
        .to_owned()
    } else {
        title
    };
    let start = folder
        .filter(|f| usable(f))
        .or_else(|| {
            last_folders()
                .get(&app_id)
                .map(PathBuf::from)
                .filter(|f| usable(f))
        })
        .unwrap_or_else(crate::home);

    let window = ndl::ApplicationWindow::new(app);
    window.set_title(Some(&title));
    window.set_default_size(960, 640);
    window.set_size_request(560, 400);
    window.set_icon_name(Some("os.nodalix.Archivador"));
    window.set_modal(modal);

    let browser = Browser::new(&window, Weak::new(), start);
    browser.set_sidebar_title(tr("Files"));
    browser.set_window_buttons(true);

    let bar = gtk::Box::new(gtk::Orientation::Vertical, 8);
    bar.add_css_class("archivador-chooser-bar");

    let name = match &kind {
        Kind::Save { name } => {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            let label = gtk::Label::new(Some(tr("Name")));
            let entry = gtk::Entry::new();
            entry.set_hexpand(true);
            entry.set_text(name);
            label.set_mnemonic_widget(Some(&entry));
            row.append(&label);
            row.append(&entry);
            bar.append(&row);
            Some(entry)
        }
        _ => None,
    };

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let filter = (!filters.is_empty()).then(|| {
        let names: Vec<&str> = filters.iter().map(|f| f.name.as_str()).collect();
        let dropdown = gtk::DropDown::from_strings(&names);
        dropdown.set_selected(current_filter.unwrap_or(0) as u32);
        dropdown.set_tooltip_text(Some(tr("Kind of file")));
        buttons.append(&dropdown);
        dropdown
    });
    let choices: Vec<(String, ChoiceWidget)> = choices
        .into_iter()
        .map(|choice| {
            let widget = if choice.options.is_empty() {
                let check = gtk::CheckButton::with_label(&choice.label);
                check.set_active(choice.initial == "true");
                buttons.append(&check);
                ChoiceWidget::Check(check)
            } else {
                let labels: Vec<&str> = choice.options.iter().map(|(_, l)| l.as_str()).collect();
                let dropdown = gtk::DropDown::from_strings(&labels);
                let initial = choice
                    .options
                    .iter()
                    .position(|(id, _)| *id == choice.initial);
                dropdown.set_selected(initial.unwrap_or(0) as u32);
                let label = gtk::Label::new(Some(&choice.label));
                label.set_mnemonic_widget(Some(&dropdown));
                buttons.append(&label);
                buttons.append(&dropdown);
                ChoiceWidget::List(
                    dropdown,
                    choice.options.into_iter().map(|(id, _)| id).collect(),
                )
            };
            (choice.id, widget)
        })
        .collect();

    let space = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    space.set_hexpand(true);
    buttons.append(&space);
    let cancel = gtk::Button::with_label(tr("Cancel"));
    buttons.append(&cancel);
    let label = accept_label.map(|l| chooser::label(&l)).unwrap_or_else(|| {
        tr(match kind {
            Kind::Open {
                directory: true, ..
            } => "Select",
            Kind::Open { .. } => "Open",
            Kind::Save { .. } | Kind::SaveFiles { .. } => "Save",
        })
        .to_owned()
    });
    let accept = gtk::Button::with_label(&label);
    accept.add_css_class("suggested-action");
    buttons.append(&accept);
    bar.append(&buttons);

    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    browser.root().set_vexpand(true);
    column.append(browser.root());
    column.append(&bar);
    let split = ndl::OverlaySplitView::new();
    split.set_sidebar(Some(browser.sidebar()));
    split.set_content(Some(&column));
    window.set_content(Some(&split));
    window.insert_action_group("win", Some(browser.actions()));

    let picker = Rc::new(Picker {
        window,
        browser,
        app_id,
        kind,
        name,
        filter,
        choices,
        accept,
        done: RefCell::new(Some(Box::new(done))),
    });
    picker.connect(&cancel, filters);
    OPEN.with(|open| open.borrow_mut().push(picker.clone()));

    set_parent(&picker.window, &parent);
    picker.window.present();
    if let Some(entry) = &picker.name {
        entry.grab_focus();
        // The name without its extension, so typing replaces only that.
        let text = entry.text();
        let stem = match text.rfind('.') {
            Some(i) if i > 0 => text[..i].chars().count(),
            _ => text.chars().count(),
        };
        entry.select_region(0, stem as i32);
    } else {
        picker.browser.focus_files();
    }
    picker
}

/// Makes the dialog belong to the window that asked, so the desktop keeps it over that window.
fn set_parent(window: &ndl::ApplicationWindow, parent: &str) {
    let Some(handle) = parent.strip_prefix("wayland:") else {
        return;
    };
    gtk::prelude::WidgetExt::realize(window.upcast_ref::<gtk::Widget>());
    if let Some(toplevel) = window
        .surface()
        .and_then(|s| s.downcast::<gdk4_wayland::WaylandToplevel>().ok())
    {
        toplevel.set_transient_for_exported(handle);
    }
}

impl Picker {
    fn connect(self: &Rc<Self>, cancel: &gtk::Button, filters: Vec<Filter>) {
        let weak = Rc::downgrade(self);
        let shows = {
            let weak = weak.clone();
            let directory = matches!(
                self.kind,
                Kind::Open {
                    directory: true,
                    ..
                } | Kind::SaveFiles { .. }
            );
            move |entry: &Entry| {
                if entry.is_dir {
                    return true;
                }
                if directory {
                    return false;
                }
                let Some(dropdown) = weak.upgrade().and_then(|p| p.filter.clone()) else {
                    return true;
                };
                filters
                    .get(dropdown.selected() as usize)
                    .is_none_or(|f| f.shows(&entry.name, |mime| is_a(&entry.name, mime)))
            }
        };
        let with = |run: fn(&Rc<Self>)| {
            let weak = weak.clone();
            move || {
                if let Some(picker) = weak.upgrade() {
                    run(&picker);
                }
            }
        };
        let open_file = {
            let weak = weak.clone();
            move |entry: &Entry| {
                if let Some(picker) = weak.upgrade() {
                    picker.open_file(entry);
                }
            }
        };
        let changed = with(Self::changed);
        let cancelled = with(|p| p.finish(Answer::Cancelled));
        self.browser.choose(Choosing {
            multiple: matches!(self.kind, Kind::Open { multiple: true, .. }),
            shows: Box::new(shows),
            open_file: Box::new(open_file),
            changed: Box::new(changed),
            cancel: Box::new(cancelled),
        });

        if let Some(dropdown) = &self.filter {
            let browser = Rc::downgrade(&self.browser);
            dropdown.connect_selected_notify(move |_| {
                if let Some(browser) = browser.upgrade() {
                    browser.refilter();
                }
            });
        }
        if let Some(entry) = &self.name {
            let update = with(Self::update_accept);
            entry.connect_changed(move |_| update());
            let accept = with(Self::accept);
            entry.connect_activate(move |_| accept());
        }
        let run = with(Self::accept);
        self.accept.connect_clicked(move |_| run());
        let run = with(|p| p.finish(Answer::Cancelled));
        cancel.connect_clicked(move |_| run());

        let keys = gtk::EventControllerKey::new();
        let run = with(|p| p.finish(Answer::Cancelled));
        keys.connect_key_pressed(move |_, key, _, _| {
            if key == gdk::Key::Escape {
                run();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        self.window.add_controller(keys);

        // The shortcuts of the files (Delete, Ctrl+A, Ctrl+V, Backspace…) come before the widget
        // that has the keyboard. While that is a text box, they are taken away so the keys edit
        // the text and nothing happens to the files.
        let browser = Rc::downgrade(&self.browser);
        self.window.connect_notify_local(Some("focus-widget"), move |window, _| {
            let Some(browser) = browser.upgrade() else {
                return;
            };
            let typing = gtk::prelude::GtkWindowExt::focus(window)
                .is_some_and(|w| w.is::<gtk::Text>() || w.is::<gtk::TextView>());
            let actions = (!typing).then(|| browser.actions());
            window.insert_action_group("win", actions);
        });

        let weak = Rc::downgrade(self);
        self.window.connect_close_request(move |_| {
            if let Some(picker) = weak.upgrade() {
                picker.answer(Answer::Cancelled);
                picker.forget();
            }
            glib::Propagation::Proceed
        });
        self.update_accept();
    }

    /// The name typed, if a file can be given it.
    fn typed(&self) -> Option<String> {
        let name = self.name.as_ref()?.text().to_string();
        names::validate(&name).is_ok().then_some(name)
    }

    fn selected_folders(&self) -> Vec<PathBuf> {
        self.browser
            .selected()
            .into_iter()
            .filter(|e| e.is_dir)
            .map(|e| e.path)
            .collect()
    }

    fn changed(self: &Rc<Self>) {
        // Picking a file in a save dialog proposes its name.
        if let Some(entry) = &self.name {
            let selected = self.browser.selected();
            if let [file] = selected.as_slice() {
                if !file.is_dir && entry.text() != file.name.as_str() {
                    entry.set_text(&file.name);
                }
            }
        }
        self.update_accept();
    }

    fn update_accept(self: &Rc<Self>) {
        let ready = self.browser.is_ready_folder();
        let recent = self.browser.current_dir() == Path::new(RECENT);
        let enabled = !self.browser.is_in_trash()
            && match &self.kind {
                Kind::Open {
                    directory: false, ..
                } => {
                    let selected = self.browser.selected();
                    selected.iter().any(|e| !e.is_dir) || selected.len() == 1
                }
                Kind::Open {
                    directory: true, ..
                }
                | Kind::SaveFiles { .. } => {
                    !self.selected_folders().is_empty() || (ready && !recent)
                }
                Kind::Save { .. } => ready && self.typed().is_some(),
            };
        self.accept.set_sensitive(enabled);
    }

    fn open_file(self: &Rc<Self>, entry: &Entry) {
        match &self.kind {
            Kind::Open {
                directory: false,
                multiple,
            } => {
                // Opening one of several selected files opens them all.
                let selected: Vec<PathBuf> = self
                    .browser
                    .selected()
                    .into_iter()
                    .filter(|e| !e.is_dir)
                    .map(|e| e.path)
                    .collect();
                if *multiple && selected.contains(&entry.path) {
                    self.chosen(selected);
                } else {
                    self.chosen(vec![entry.path.clone()]);
                }
            }
            Kind::Save { .. } => {
                if let Some(name) = &self.name {
                    name.set_text(&entry.name);
                    self.accept();
                }
            }
            Kind::Open {
                directory: true, ..
            }
            | Kind::SaveFiles { .. } => {}
        }
    }

    /// The button at the bottom, and Enter in the name box.
    fn accept(self: &Rc<Self>) {
        if !self.accept.is_sensitive() {
            return;
        }
        match &self.kind {
            Kind::Open {
                directory: false,
                multiple,
            } => {
                let selected = self.browser.selected();
                let mut files: Vec<PathBuf> = selected
                    .iter()
                    .filter(|e| !e.is_dir)
                    .map(|e| e.path.clone())
                    .collect();
                if !*multiple {
                    files.truncate(1);
                }
                if !files.is_empty() {
                    self.chosen(files);
                } else if let Some(folder) = selected.first() {
                    self.browser.navigate(folder.path.clone());
                }
            }
            Kind::Open {
                directory: true,
                multiple,
            } => {
                let mut folders = self.selected_folders();
                if folders.is_empty() {
                    folders.push(self.browser.current_dir());
                }
                if !*multiple {
                    folders.truncate(1);
                }
                self.chosen(folders);
            }
            Kind::SaveFiles { names } => {
                let folder = self
                    .selected_folders()
                    .into_iter()
                    .next()
                    .unwrap_or_else(|| self.browser.current_dir());
                self.chosen(chooser::save_all_targets(&folder, names));
            }
            Kind::Save { .. } => self.save(),
        }
    }

    fn save(self: &Rc<Self>) {
        let Some(name) = self.typed() else {
            return;
        };
        let Ok(target) = chooser::save_target(&self.browser.current_dir(), &name) else {
            return;
        };
        match self.browser.entry_named(&name) {
            Some(entry) if entry.is_dir => {
                self.browser.navigate(entry.path);
            }
            Some(_) => {
                let weak = Rc::downgrade(self);
                dialogs::confirm(
                    &self.window,
                    &fmt("Replace {}?", &name),
                    tr("A file with this name is already there. Its contents will be lost."),
                    "Replace",
                    true,
                    move || {
                        if let Some(picker) = weak.upgrade() {
                            picker.chosen(vec![target.clone()]);
                        }
                    },
                );
            }
            None => self.chosen(vec![target]),
        }
    }

    fn chosen(self: &Rc<Self>, paths: Vec<PathBuf>) {
        let choices = self
            .choices
            .iter()
            .map(|(id, widget)| {
                let value = match widget {
                    ChoiceWidget::Check(check) => check.is_active().to_string(),
                    ChoiceWidget::List(dropdown, ids) => ids
                        .get(dropdown.selected() as usize)
                        .cloned()
                        .unwrap_or_default(),
                };
                (id.clone(), value)
            })
            .collect();
        let folder = if self.browser.is_ready_folder() {
            Some(self.browser.current_dir())
        } else {
            paths.first().and_then(|p| p.parent()).map(PathBuf::from)
        };
        if let Some(folder) = folder {
            remember(&self.app_id, &folder);
        }
        if matches!(self.kind, Kind::Open { .. }) {
            let recent = gtk::RecentManager::default();
            for path in paths.iter().filter(|p| !p.is_dir()) {
                recent.add_item(&gio::File::for_path(path).uri());
            }
        }
        let filter = self.filter.as_ref().map(|d| d.selected() as usize);
        self.finish(Answer::Chosen {
            paths,
            choices,
            filter,
        });
    }

    /// Answers once; whatever comes after is ignored.
    fn answer(&self, answer: Answer) {
        let done = self.done.borrow_mut().take();
        if let Some(done) = done {
            done(answer);
        }
    }

    fn forget(self: &Rc<Self>) {
        OPEN.with(|open| open.borrow_mut().retain(|p| !Rc::ptr_eq(p, self)));
    }

    fn finish(self: &Rc<Self>, answer: Answer) {
        self.answer(answer);
        self.window.destroy();
        self.forget();
    }

    /// The program that asked takes its question back.
    pub fn end(self: &Rc<Self>) {
        self.finish(Answer::Ended);
    }
}
