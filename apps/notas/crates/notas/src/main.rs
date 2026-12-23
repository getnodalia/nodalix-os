//! Nodalix Notes: Markdown files in a folder.

mod i18n;
mod text;
mod window;

use ndl::gtk::glib;
use nodalia_gtk as ndl;

const APP_ID: &str = "os.nodalix.Notes";
const STYLE: &str = include_str!("style.css");
/// The app's own icon (`os.nodalix.Notes`) comes with the icon theme; until it does, the theme's
/// generic text editor icon stands in.
const ICON: &str = "accessories-text-editor";

const ACCELS: &[(&str, &[&str])] = &[
    ("win.new", &["<Control>n"]),
    ("win.new-folder", &["<Control><Shift>n"]),
    ("win.find", &["<Control>f"]),
    ("win.save", &["<Control>s"]),
    ("win.print", &["<Control>p"]),
    ("win.pin", &["<Control>d"]),
    ("win.bold", &["<Control>b"]),
    ("win.italic", &["<Control>i"]),
    ("win.checklist", &["<Control><Shift>l"]),
    ("win.refresh", &["<Control>r", "F5"]),
    ("window.close", &["<Control>w"]),
];

fn main() -> glib::ExitCode {
    nodalix_ui::run(APP_ID, STYLE, ACCELS, window::Window::new)
}
