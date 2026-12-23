//! Nodalix Notes: Markdown files in a folder.

mod app;
mod drawing;
mod editor;
mod i18n;
mod panes;
mod pictures;
mod tables;
#[cfg(test)]
mod tests;

use std::process::ExitCode;

use nodalix_nui::Spec;

const APP_ID: &str = "os.nodalix.Notes";

fn main() -> ExitCode {
    nodalix_nui::run(
        Spec {
            app_id: APP_ID,
            title: i18n::tr("Notes"),
            size: [1040.0, 680.0],
            min_size: [640.0, 360.0],
        },
        app::Notes::new,
    )
}
