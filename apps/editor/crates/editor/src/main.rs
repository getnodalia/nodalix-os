//! Nodalix Text Editor: plain text and code, one document per window.

mod document;
mod i18n;
mod prefs;
mod search;
mod window;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use ndl::gtk::{self, gio, glib, prelude::*};
use nodalia_gtk as ndl;
use nodalix_ui::Settings;

use crate::window::{App, EditorWindow};

const APP_ID: &str = "os.nodalix.Editor";
const STYLE: &str = include_str!("style.css");
/// The app's own icon (`os.nodalix.Editor`) comes with the icon theme; until it does, the theme's
/// generic text editor icon stands in.
const ICON: &str = "os.nodalix.Editor";

const ACCELS: &[(&str, &[&str])] = &[
    ("win.new-tab", &["<Control>t"]),
    ("win.close-tab", &["<Control>w"]),
    ("win.reopen-tab", &["<Control><Shift>t"]),
    ("win.next-tab", &["<Control>Page_Down", "<Control>Tab"]),
    (
        "win.previous-tab",
        &["<Control>Page_Up", "<Control><Shift>Tab"],
    ),
    ("win.tab-1", &["<Alt>1"]),
    ("win.tab-2", &["<Alt>2"]),
    ("win.tab-3", &["<Alt>3"]),
    ("win.tab-4", &["<Alt>4"]),
    ("win.tab-5", &["<Alt>5"]),
    ("win.tab-6", &["<Alt>6"]),
    ("win.tab-7", &["<Alt>7"]),
    ("win.tab-8", &["<Alt>8"]),
    ("win.tab-9", &["<Alt>9"]),
    ("win.open", &["<Control>o"]),
    ("win.save", &["<Control>s"]),
    ("win.save-as", &["<Control><Shift>s"]),
    ("win.print", &["<Control>p"]),
    ("win.new-window", &["<Control>n"]),
    ("win.find", &["<Control>f"]),
    ("win.replace", &["<Control>h"]),
    ("win.find-next", &["<Control>g"]),
    ("win.find-previous", &["<Control><Shift>g"]),
    ("win.goto", &["<Control>l"]),
    ("win.palette", &["<Control><Shift>p"]),
    (
        "win.zoom-in",
        &["<Control>plus", "<Control>equal", "<Control>KP_Add"],
    ),
    ("win.zoom-out", &["<Control>minus", "<Control>KP_Subtract"]),
    ("win.zoom-reset", &["<Control>0"]),
    ("app.quit", &["<Control>q"]),
];

/// The open windows.
struct Editors {
    app: gtk::Application,
    windows: RefCell<Vec<Rc<EditorWindow>>>,
    settings: RefCell<Settings>,
    me: Weak<Editors>,
}

impl Editors {
    fn new(app: &gtk::Application) -> Rc<Self> {
        Rc::new_cyclic(|me| Self {
            app: app.clone(),
            windows: RefCell::new(Vec::new()),
            settings: RefCell::new(Settings::open("editor")),
            me: me.clone(),
        })
    }

    /// The number for a new empty file, not one that is in use.
    fn number(&self) -> usize {
        let used: Vec<usize> = self
            .windows
            .borrow()
            .iter()
            .flat_map(|w| w.numbers())
            .collect();
        editor_core::tabs::free_number(&used)
    }

    /// Keeps the list of open files, so that a restart or a crash does not lose it.
    fn remember_open(&self) {
        let files: Vec<PathBuf> = self
            .windows
            .borrow()
            .iter()
            .flat_map(|w| w.files())
            .collect();
        if !self.windows.borrow().is_empty() {
            self.remember(&files);
        }
    }

    fn create(self: &Rc<Self>) -> Rc<EditorWindow> {
        let new_window = {
            let me = self.me.clone();
            Rc::new(move || {
                if let Some(me) = me.upgrade() {
                    me.create().window.present();
                }
            })
        };
        let number = {
            let me = self.me.clone();
            Rc::new(move || me.upgrade().map_or(1, |me| me.number()))
        };
        let changed = {
            let me = self.me.clone();
            Rc::new(move || {
                if let Some(me) = me.upgrade() {
                    me.remember_open();
                }
            })
        };
        let window = EditorWindow::new(
            &self.app,
            App {
                new_window,
                number,
                changed,
            },
        );
        let me = Rc::downgrade(self);
        let closing = Rc::downgrade(&window);
        window.window.connect_close_request(move |_| {
            // Only reached once the window really closes: the window's own handler has said Stop
            // while there is something to save.
            if let (Some(me), Some(closing)) = (me.upgrade(), closing.upgrade()) {
                me.windows.borrow_mut().retain(|w| !Rc::ptr_eq(w, &closing));
                // The last window's files are the ones to come back to.
                if me.windows.borrow().is_empty() {
                    me.remember(&closing.files());
                } else {
                    me.remember_open();
                }
            }
            glib::Propagation::Proceed
        });
        self.windows.borrow_mut().push(window.clone());
        window
    }

    fn remember(&self, files: &[PathBuf]) {
        let files: Vec<String> = files
            .iter()
            .filter_map(|p| p.to_str().map(str::to_string))
            .collect();
        if self.settings.borrow().list("session") != files {
            self.settings.borrow().set_list("session", &files);
        }
    }

    /// The window that was last in use.
    fn front(&self) -> Option<Rc<EditorWindow>> {
        let windows = self.windows.borrow();
        self.app
            .active_window()
            .and_then(|active| {
                windows
                    .iter()
                    .find(|w| w.window.upcast_ref::<gtk::Window>() == &active)
            })
            .or_else(|| windows.last())
            .cloned()
    }

    /// Opens each file (with the line to go to) in a tab; an empty list is a new window, or at
    /// the start the files that were open last.
    fn open(self: &Rc<Self>, files: &[(PathBuf, Option<u32>)]) {
        if files.is_empty() {
            let restore =
                self.windows.borrow().is_empty() && self.settings.borrow().flag("restore", true);
            let session = if restore {
                self.settings.borrow().list("session")
            } else {
                Vec::new()
            };
            let window = self.create();
            for path in session.into_iter().map(PathBuf::from) {
                if path.is_file() {
                    window.open(path, None);
                }
            }
            window.window.present();
            return;
        }
        for (path, line) in files {
            let held = self
                .windows
                .borrow()
                .iter()
                .find(|w| w.show_path(path, *line))
                .cloned();
            let window = held.unwrap_or_else(|| {
                let window = self.front().unwrap_or_else(|| self.create());
                window.open(path.clone(), *line);
                window
            });
            window.window.present();
        }
    }

    fn actions(self: &Rc<Self>) {
        let restore = gio::SimpleAction::new_stateful(
            "restore",
            None,
            &self.settings.borrow().flag("restore", true).to_variant(),
        );
        let me = Rc::downgrade(self);
        restore.connect_activate(move |action, _| {
            let Some(me) = me.upgrade() else { return };
            let on = !action.state().and_then(|s| s.get::<bool>()).unwrap_or(true);
            action.set_state(&on.to_variant());
            me.settings.borrow().set_flag("restore", on);
        });
        self.app.add_action(&restore);
        let quit = gio::SimpleAction::new("quit", None);
        let me = Rc::downgrade(self);
        quit.connect_activate(move |_, _| {
            let Some(me) = me.upgrade() else { return };
            let windows = me.windows.borrow().clone();
            // Each asks about its own unsaved files.
            for window in windows {
                window.window.close();
            }
        });
        self.app.add_action(&quit);
    }
}

fn main() -> glib::ExitCode {
    let app = gtk::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    app.connect_startup(|app| {
        nodalix_ui::init(STYLE);
        for (action, keys) in ACCELS {
            app.set_accels_for_action(action, keys);
        }
    });
    let editors = Editors::new(&app);
    app.connect_startup({
        let editors = editors.clone();
        move |_| editors.actions()
    });
    app.connect_command_line(move |_, line| {
        let cwd = line.cwd().unwrap_or_else(|| PathBuf::from("/"));
        let files = files_from(
            line.arguments()
                .iter()
                .skip(1)
                .map(|a| a.to_string_lossy().into_owned()),
            &cwd,
        );
        editors.open(&files);
        0.into()
    });
    app.run()
}

/// The files named on the command line. `+N` before a name puts the cursor on line N, and `--`
/// ends the options.
fn files_from(
    args: impl Iterator<Item = String>,
    cwd: &std::path::Path,
) -> Vec<(PathBuf, Option<u32>)> {
    let mut files = Vec::new();
    let mut line = None;
    let mut options = true;
    for arg in args {
        if options && arg == "--" {
            options = false;
            continue;
        }
        if options {
            if let Some(n) = arg.strip_prefix('+').and_then(|n| n.parse::<u32>().ok()) {
                line = Some(n);
                continue;
            }
        }
        if let Some(path) = gio::File::for_commandline_arg_and_cwd(&arg, cwd).path() {
            files.push((path, line.take()));
        }
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Vec<(PathBuf, Option<u32>)> {
        files_from(
            args.iter().map(|a| a.to_string()),
            std::path::Path::new("/work"),
        )
    }

    #[test]
    fn names_are_made_absolute() {
        assert_eq!(
            parse(&["a.txt", "/etc/hosts"]),
            vec![
                (PathBuf::from("/work/a.txt"), None),
                (PathBuf::from("/etc/hosts"), None)
            ]
        );
    }

    #[test]
    fn a_line_applies_to_the_next_file_only() {
        assert_eq!(
            parse(&["+12", "a.txt", "b.txt"]),
            vec![
                (PathBuf::from("/work/a.txt"), Some(12)),
                (PathBuf::from("/work/b.txt"), None)
            ]
        );
    }

    #[test]
    fn after_double_dash_everything_is_a_file() {
        assert_eq!(
            parse(&["--", "+3"]),
            vec![(PathBuf::from("/work/+3"), None)]
        );
    }
}
