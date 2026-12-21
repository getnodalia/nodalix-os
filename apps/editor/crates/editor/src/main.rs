//! Nodalix Text Editor: plain text and code, one document per window.

mod i18n;
mod prefs;
mod search;
mod window;

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use ndl::gtk::{self, gio, glib, prelude::*};
use nodalia_gtk as ndl;

use crate::i18n::tr;
use crate::window::{EditorWindow, Opener};

const APP_ID: &str = "os.nodalix.Editor";
const STYLE: &str = include_str!("style.css");
/// The app's own icon (`os.nodalix.Editor`) comes with the icon theme; until it does, the theme's
/// generic text editor icon stands in.
const ICON: &str = "accessories-text-editor";

const ACCELS: &[(&str, &[&str])] = &[
    ("win.open", &["<Control>o"]),
    ("win.save", &["<Control>s"]),
    ("win.save-as", &["<Control><Shift>s"]),
    ("win.new-window", &["<Control>n"]),
    ("win.find", &["<Control>f"]),
    ("win.replace", &["<Control>h"]),
    ("win.find-next", &["<Control>g"]),
    ("win.find-previous", &["<Control><Shift>g"]),
    ("win.goto", &["<Control>l"]),
    (
        "win.zoom-in",
        &["<Control>plus", "<Control>equal", "<Control>KP_Add"],
    ),
    ("win.zoom-out", &["<Control>minus", "<Control>KP_Subtract"]),
    ("win.zoom-reset", &["<Control>0"]),
    ("window.close", &["<Control>w"]),
];

/// The open windows.
struct Editors {
    app: gtk::Application,
    windows: RefCell<Vec<Rc<EditorWindow>>>,
    /// How many empty documents have been started, for their names.
    started: Cell<usize>,
    me: Weak<Editors>,
}

impl Editors {
    fn new(app: &gtk::Application) -> Rc<Self> {
        Rc::new_cyclic(|me| Self {
            app: app.clone(),
            windows: RefCell::new(Vec::new()),
            started: Cell::new(0),
            me: me.clone(),
        })
    }

    fn opener(&self) -> Opener {
        let me = self.me.clone();
        Rc::new(move |paths| {
            if let Some(me) = me.upgrade() {
                if paths.is_empty() {
                    me.open(&[]);
                } else {
                    let files: Vec<_> = paths.into_iter().map(|p| (p, None)).collect();
                    me.open(&files);
                }
            }
        })
    }

    fn create(self: &Rc<Self>) -> Rc<EditorWindow> {
        let n = self.started.get();
        self.started.set(n + 1);
        let name = if n == 0 {
            tr("Untitled").to_string()
        } else {
            format!("{} {}", tr("Untitled"), n + 1)
        };
        let window = EditorWindow::new(&self.app, name, self.opener());
        let me = Rc::downgrade(self);
        let closing = Rc::downgrade(&window);
        window.window.connect_close_request(move |_| {
            // Only reached once the window really closes: the window's own handler has said Stop
            // while there is something to save.
            if let (Some(me), Some(closing)) = (me.upgrade(), closing.upgrade()) {
                me.windows.borrow_mut().retain(|w| !Rc::ptr_eq(w, &closing));
            }
            glib::Propagation::Proceed
        });
        self.windows.borrow_mut().push(window.clone());
        window
    }

    /// Opens each file (with the line to go to) in a window of its own; an empty list is a new
    /// empty window. A file that is already open is brought to the front, and an empty window is
    /// used before another one is made.
    fn open(self: &Rc<Self>, files: &[(PathBuf, Option<u32>)]) {
        if files.is_empty() {
            let window = self
                .windows
                .borrow()
                .iter()
                .find(|w| w.is_pristine())
                .cloned();
            window.unwrap_or_else(|| self.create()).window.present();
            return;
        }
        for (path, line) in files {
            let open = self
                .windows
                .borrow()
                .iter()
                .find(|w| w.path().as_ref() == Some(path))
                .cloned();
            if let Some(window) = open {
                if let Some(line) = line {
                    window.jump(*line);
                }
                window.window.present();
                continue;
            }
            let pristine = self
                .windows
                .borrow()
                .iter()
                .find(|w| w.is_pristine())
                .cloned();
            let window = pristine.unwrap_or_else(|| self.create());
            window.open_path(path.clone(), *line);
            window.window.present();
        }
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
