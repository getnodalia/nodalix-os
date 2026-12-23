//! Nodalix Text Editor: plain text and code, in tabs.

mod app;
mod i18n;
#[cfg(test)]
mod tests;
mod view;

use std::process::ExitCode;

use nodalix_nui::Spec;

pub const APP_ID: &str = "os.nodalix.Editor";
pub const SIZE: [f32; 2] = [900.0, 680.0];
pub const MIN_SIZE: [f32; 2] = [520.0, 360.0];

fn main() -> ExitCode {
    nodalix_nui::run(
        Spec {
            app_id: APP_ID,
            title: i18n::tr("Text Editor"),
            size: SIZE,
            min_size: MIN_SIZE,
        },
        app::Editor::new,
    )
}
