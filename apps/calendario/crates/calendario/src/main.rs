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
    nodalix_nui::run(
        Spec {
            app_id: APP_ID,
            title: i18n::tr("Calendar"),
            size: [1100.0, 720.0],
            min_size: [760.0, 520.0],
        },
        app::Calendar::new,
    )
}
