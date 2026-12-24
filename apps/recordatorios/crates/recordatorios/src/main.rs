//! Nodalix Reminders: task lists kept in Evolution Data Server.

mod app;
mod i18n;
mod sheets;
mod store;
#[cfg(test)]
mod tests;

use std::process::ExitCode;

use nodalix_nui::Spec;

const APP_ID: &str = "os.nodalix.Reminders";

fn main() -> ExitCode {
    nodalix_nui::run(
        Spec {
            app_id: APP_ID,
            title: i18n::tr("Reminders"),
            size: [880.0, 640.0],
            min_size: [560.0, 360.0],
        },
        app::Reminders::new,
    )
}
