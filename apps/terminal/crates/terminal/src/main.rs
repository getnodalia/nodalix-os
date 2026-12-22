//! Nodalix Terminal.

mod colors;
mod i18n;
mod pane;
mod prefs;
mod tab;
mod window;

use std::cell::RefCell;
use std::rc::Rc;

use ndl::gtk::{self, gio, glib, prelude::*};
use nodalia_gtk as ndl;
use terminal_core::{parse_args, Launch, Settings};

use crate::pane::Start;
use crate::window::{default_start, TermWindow};

const APP_ID: &str = "os.nodalix.Terminal";
const STYLE: &str = include_str!("style.css");
/// The app's own icon (`os.nodalix.Terminal`) comes with the icon theme; until it does, the
/// theme's generic terminal icon stands in.
const ICON: &str = "os.nodalix.Terminal";

/// Shortcuts: `(action, accelerators)`.
const ACCELS: &[(&str, &[&str])] = &[
    ("win.new-tab", &["<Control><Shift>t"]),
    ("app.new-window", &["<Control><Shift>n"]),
    ("win.close-pane", &["<Control><Shift>w"]),
    ("win.split-right", &["<Control><Shift>o"]),
    ("win.split-down", &["<Control><Shift>e"]),
    // Ctrl+Alt+Left and Right also change workspace in GNOME, so Ctrl+Shift works too.
    (
        "win.focus-left",
        &["<Control><Shift>Left", "<Control><Alt>Left"],
    ),
    (
        "win.focus-right",
        &["<Control><Shift>Right", "<Control><Alt>Right"],
    ),
    ("win.focus-up", &["<Control><Shift>Up", "<Control><Alt>Up"]),
    (
        "win.focus-down",
        &["<Control><Shift>Down", "<Control><Alt>Down"],
    ),
    ("win.zoom-pane", &["<Control><Shift>Return"]),
    ("win.fullscreen", &["F11"]),
    ("win.copy", &["<Control><Shift>c"]),
    ("win.paste", &["<Control><Shift>v"]),
    ("win.select-all", &["<Control><Shift>a"]),
    ("win.find", &["<Control><Shift>f"]),
    ("win.find-next", &["<Control><Shift>g", "F3"]),
    ("win.find-previous", &["<Control><Shift>h", "<Shift>F3"]),
    (
        "win.zoom-in",
        &["<Control>plus", "<Control>equal", "<Control>KP_Add"],
    ),
    ("win.zoom-out", &["<Control>minus", "<Control>KP_Subtract"]),
    ("win.zoom-reset", &["<Control>0", "<Control>KP_0"]),
    ("win.next-tab", &["<Control>Page_Down", "<Control>Tab"]),
    (
        "win.previous-tab",
        &["<Control>Page_Up", "<Control><Shift>Tab"],
    ),
    ("win.palette", &["<Control><Shift>p"]),
    ("win.preferences", &["<Control>comma"]),
    ("win.shortcuts", &["<Control>question"]),
    ("win.tab-1", &["<Alt>1"]),
    ("win.tab-2", &["<Alt>2"]),
    ("win.tab-3", &["<Alt>3"]),
    ("win.tab-4", &["<Alt>4"]),
    ("win.tab-5", &["<Alt>5"]),
    ("win.tab-6", &["<Alt>6"]),
    ("win.tab-7", &["<Alt>7"]),
    ("win.tab-8", &["<Alt>8"]),
    ("win.tab-9", &["<Alt>9"]),
];

struct State {
    settings: Rc<RefCell<Settings>>,
}

fn main() -> glib::ExitCode {
    let app = gtk::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    let state = Rc::new(State {
        settings: Rc::new(RefCell::new(prefs::load())),
    });
    app.connect_startup({
        let state = state.clone();
        move |app| {
            nodalix_ui::init(STYLE);
            prefs::apply_appearance(state.settings.borrow().appearance);
            for (action, accels) in ACCELS {
                app.set_accels_for_action(action, accels);
            }
            let new_window = gio::SimpleAction::new("new-window", None);
            let weak = app.downgrade();
            let state = state.clone();
            new_window.connect_activate(move |_, _| {
                if let Some(app) = weak.upgrade() {
                    open_window(&app, &state, &default_start(None));
                }
            });
            app.add_action(&new_window);
        }
    });
    app.connect_command_line({
        let state = state.clone();
        move |app, line| {
            let args = line.arguments();
            let words: Vec<String> = args
                .iter()
                .skip(1)
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            let launch = match parse_args(words) {
                Ok(launch) => launch,
                Err(error) => {
                    eprintln!("nodalix-terminal: {error}");
                    return 2.into();
                }
            };
            start(app, &state, &launch, line.cwd().as_deref());
            0.into()
        }
    });
    app.run()
}

/// Opens what a start asked for: a new window, or a tab of the one that is open.
fn start(
    app: &gtk::Application,
    state: &Rc<State>,
    launch: &Launch,
    cwd: Option<&std::path::Path>,
) {
    let dir = launch
        .working_dir
        .clone()
        .map(|d| {
            if d.is_relative() {
                cwd.map_or(d.clone(), |c| c.join(&d))
            } else {
                d
            }
        })
        .or_else(|| cwd.map(std::path::Path::to_path_buf));
    let mut start = default_start(dir.as_deref());
    if let Some(command) = &launch.command {
        start.argv = command.clone();
        start.explicit_command = true;
    }
    start.title = launch.title.clone();
    if launch.new_tab {
        if let Some(window) = app.active_window() {
            if let Some(term) = find_window(&window) {
                term.add_tab(&start);
                window.present();
                return;
            }
        }
    }
    open_window(app, state, &start);
}

thread_local! {
    static WINDOWS: RefCell<Vec<Rc<TermWindow>>> = const { RefCell::new(Vec::new()) };
}

fn find_window(window: &gtk::Window) -> Option<Rc<TermWindow>> {
    WINDOWS.with(|w| {
        w.borrow()
            .iter()
            .find(|t| t.window.upcast_ref::<gtk::Window>() == window)
            .cloned()
    })
}

fn open_window(app: &gtk::Application, state: &Rc<State>, start: &Start) {
    let term = TermWindow::new(app, state.settings.clone(), start);
    // Let go of the window when it closes. Left here until the process ends, it would be torn
    // down while this list is being destroyed, and that aborts the process. The window's own
    // handler runs first and stops the signal while it asks about a running program.
    let weak = Rc::downgrade(&term);
    term.window.connect_close_request(move |_| {
        if let Some(term) = weak.upgrade() {
            WINDOWS.with(|w| w.borrow_mut().retain(|t| !Rc::ptr_eq(t, &term)));
        }
        glib::Propagation::Proceed
    });
    WINDOWS.with(|w| w.borrow_mut().push(term.clone()));
    term.window.present();
}
