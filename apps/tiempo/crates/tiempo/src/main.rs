//! Nodalix Weather: the forecast of MET Norway for the places you choose.

mod i18n;
mod views;
mod window;

use ndl::gtk::glib;
use nodalia_gtk as ndl;

const APP_ID: &str = "os.nodalix.Weather";
const STYLE: &str = include_str!("style.css");
/// The app's own icon (`os.nodalix.Weather`) comes with the icon theme; until it does, the
/// theme's generic one stands in.
const ICON: &str = "weather-few-clouds-symbolic";

const ACCELS: &[(&str, &[&str])] = &[
    ("win.add", &["<Control>n", "<Control>f"]),
    ("win.here", &["<Control>l"]),
    ("win.refresh", &["<Control>r", "F5"]),
    ("window.close", &["<Control>w"]),
];

fn main() -> glib::ExitCode {
    nodalix_ui::run(APP_ID, STYLE, ACCELS, window::Window::new)
}
