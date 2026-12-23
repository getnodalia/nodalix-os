//! Nodalix Maps: OpenStreetMap, with place search and routes.

mod i18n;
mod map;
mod window;

use ndl::gtk::glib;
use nodalia_gtk as ndl;

const APP_ID: &str = "os.nodalix.Maps";
const STYLE: &str = include_str!("style.css");
/// The app's own icon (`os.nodalix.Maps`) comes with the icon theme; until it does, the theme's
/// generic one stands in.
const ICON: &str = "mark-location-symbolic";

const ACCELS: &[(&str, &[&str])] = &[
    ("win.search", &["<Control>f"]),
    ("win.here", &["<Control>l"]),
    ("win.route", &["<Control>d"]),
    ("win.zoom-in", &["<Control>plus", "<Control>equal"]),
    ("win.zoom-out", &["<Control>minus"]),
    ("win.back", &["Escape"]),
    ("win.print", &["<Control>p"]),
    ("window.close", &["<Control>w"]),
];

fn main() -> glib::ExitCode {
    nodalix_ui::run(APP_ID, STYLE, ACCELS, window::Window::new)
}
