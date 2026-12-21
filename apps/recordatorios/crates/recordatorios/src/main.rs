//! Nodalix Reminders: task lists kept in Evolution Data Server.

mod dialog;
mod i18n;
mod window;

use ndl::gtk::glib;
use nodalia_gtk as ndl;

const APP_ID: &str = "os.nodalix.Reminders";
const STYLE: &str = include_str!("style.css");
/// The app's own icon (`os.nodalix.Reminders`) comes with the icon theme; until it does, the
/// theme's generic one stands in.
const ICON: &str = "view-list-bullet-symbolic";

const ACCELS: &[(&str, &[&str])] = &[
    ("win.new", &["<Control>n"]),
    ("win.new-list", &["<Control><Shift>n"]),
    ("win.show-done", &["<Control>h"]),
    ("win.refresh", &["<Control>r", "F5"]),
    ("window.close", &["<Control>w"]),
];

fn main() -> glib::ExitCode {
    nodalix_ui::run(APP_ID, STYLE, ACCELS, window::Window::new)
}
