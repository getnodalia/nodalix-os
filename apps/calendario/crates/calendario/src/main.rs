//! Nodalix Calendar: the events kept in Evolution Data Server.

mod app;
mod editor;
mod i18n;
mod mini;
mod month;
mod store;
#[cfg(test)]
mod tests;
mod week;

use std::process::ExitCode;

use nodalix_nui::Spec;

const APP_ID: &str = "os.nodalix.Calendar";

fn main() -> ExitCode {
    let spec = Spec {
        app_id: APP_ID,
        title: i18n::tr("Calendar"),
        size: [1100.0, 720.0],
        min_size: [760.0, 520.0],
    };
    // The desktop hands a second launch to the first as URIs. A naked flag
    // and date would both become local file names before reaching the window.
    let mut args = std::env::args_os().skip(1);
    let action = match args.next().as_deref().and_then(|flag| flag.to_str()) {
        Some("--day") => app::DAY_URI,
        Some("--new-event") => app::NEW_URI,
        _ => return nodalix_nui::run(spec, app::Calendar::new),
    };
    let Some(day) = args.next().and_then(|s| s.into_string().ok()) else {
        return ExitCode::FAILURE;
    };
    if args.next().is_some() || app::day_argument(&day).is_none() {
        return ExitCode::FAILURE;
    }
    nodalix_nui::run_with(
        spec,
        nodalix_nui::Start::default(),
        vec![format!("{action}{day}")],
        app::Calendar::new,
    )
}
