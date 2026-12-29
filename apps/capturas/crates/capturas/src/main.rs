//! Nodalix Screenshot: the screen, an area or a window, through the desktop's screenshot portal.
//!
//! The picture is taken by a process of its own with no window, so that no window of this app is
//! in it on any desktop; that process then opens the window with the result.

mod app;
mod i18n;
mod portal;
mod shot;
#[cfg(test)]
mod tests;

use std::process::ExitCode;

use capturas_core::parse_args;
use nodalix_nui::Spec;

pub const APP_ID: &str = "os.nodalix.Screenshot";

fn main() -> ExitCode {
    nodalix_nui::adopt_locale();
    let arguments: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let request = parse_args(arguments.iter().cloned());
    if let Some(mode) = request.mode {
        let back = arguments.iter().any(|a| a == shot::BACK);
        shot::take(mode, request.delay, back);
        return ExitCode::SUCCESS;
    }
    nodalix_nui::run(
        Spec {
            app_id: APP_ID,
            title: i18n::tr("Screenshot"),
            size: [560.0, 600.0],
            min_size: [440.0, 500.0],
        },
        app::Shot::new,
    )
}
