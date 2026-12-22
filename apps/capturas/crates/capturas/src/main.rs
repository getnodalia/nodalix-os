//! Nodalix Screenshot: the screen, an area or a window, through the desktop's screenshot portal.

mod i18n;
mod portal;
mod window;

use std::cell::RefCell;
use std::rc::Rc;

use capturas_core::{parse_args, Mode};
use ndl::gtk::{self, gio, glib, prelude::*};
use nodalia_gtk as ndl;

use crate::window::ShotWindow;

const APP_ID: &str = "os.nodalix.Screenshot";
const STYLE: &str = include_str!("style.css");
/// The app's own icon (`os.nodalix.Screenshot`) comes with the icon theme; until it does, the
/// theme's generic screenshot icon stands in.
const ICON: &str = "os.nodalix.Screenshot";

/// What to do with the picture just taken, and taking another: `(action, keys)`.
const ACCELS: &[(&str, &[&str])] = &[
    ("win.copy", &["<Control>c"]),
    ("win.trash", &["Delete"]),
    ("win.again", &["<Control>n"]),
];

fn main() -> glib::ExitCode {
    let app = gtk::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    app.connect_startup(|app| {
        nodalix_ui::init(STYLE);
        nodalix_ui::closing_keys(app);
        for (action, keys) in ACCELS {
            app.set_accels_for_action(action, keys);
        }
    });
    // The one window, held here so that its buttons (which hold it weakly) keep working.
    let slot: Rc<RefCell<Option<Rc<ShotWindow>>>> = Rc::new(RefCell::new(None));
    app.connect_command_line(move |app, line| {
        let request = parse_args(
            line.arguments()
                .iter()
                .skip(1)
                .map(|a| a.to_string_lossy().into_owned()),
        );
        let existing = slot.borrow().clone();
        let window = existing.unwrap_or_else(|| {
            let window = ShotWindow::new(app);
            let held = Rc::downgrade(&slot);
            window.window.connect_close_request(move |_| {
                if let Some(held) = held.upgrade() {
                    held.borrow_mut().take();
                }
                glib::Propagation::Proceed
            });
            *slot.borrow_mut() = Some(window.clone());
            window
        });
        match request.mode {
            // From a shortcut: take the picture at once, and show the window with the result.
            Some(mode @ (Mode::Screen | Mode::Interactive)) => window.take(mode, request.delay),
            None => window.window.present(),
        }
        0.into()
    });
    app.run()
}
