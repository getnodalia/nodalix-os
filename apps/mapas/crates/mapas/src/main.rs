//! Nodalix Maps: OpenStreetMap, with place search and routes.

mod app;
mod i18n;
mod map;
mod net;
#[cfg(test)]
mod tests;

use std::process::ExitCode;

use nodalix_nui::Spec;

const APP_ID: &str = "os.nodalix.Maps";

fn main() -> ExitCode {
    nodalix_nui::run(
        Spec {
            app_id: APP_ID,
            title: i18n::tr("Maps"),
            size: [1000.0, 700.0],
            min_size: [680.0, 440.0],
        },
        app::Maps::new,
    )
}
