//! Nodalix Calendar: the events kept in Evolution Data Server.

mod editor;
mod i18n;
mod mini;
mod month;
mod week;
mod window;

use ndl::gtk::glib;
use nodalia_gtk as ndl;

const APP_ID: &str = "os.nodalix.Calendar";
const STYLE: &str = include_str!("style.css");
/// The app's own icon (`os.nodalix.Calendar`) comes with the icon theme; until it does, the
/// theme's generic calendar icon stands in.
const ICON: &str = "x-office-calendar";

const ACCELS: &[(&str, &[&str])] = &[
    ("win.new", &["<Control>n"]),
    ("win.quick", &["<Control><Shift>n"]),
    ("win.find", &["<Control>f"]),
    ("win.today", &["<Control>t"]),
    ("win.previous", &["<Alt>Left", "<Control>Page_Up"]),
    ("win.next", &["<Alt>Right", "<Control>Page_Down"]),
    ("win.view::day", &["<Control>1"]),
    ("win.view::week", &["<Control>2"]),
    ("win.view::month", &["<Control>3"]),
    ("win.sidebar", &["F9"]),
    ("win.refresh", &["<Control>r", "F5"]),
    ("window.close", &["<Control>w"]),
];

fn main() -> glib::ExitCode {
    nodalix_ui::run(APP_ID, STYLE, ACCELS, window::Window::new)
}
