//! Nodalix Weather: the forecast of MET Norway for the places you choose.

mod app;
mod i18n;
mod net;
mod page;
mod picture;
mod search;
#[cfg(test)]
mod tests;

use std::process::ExitCode;

use nodalix_nui::Spec;

const APP_ID: &str = "os.nodalix.Weather";

fn main() -> ExitCode {
    nodalix_nui::run(
        Spec {
            app_id: APP_ID,
            title: i18n::tr("Weather"),
            size: [880.0, 720.0],
            min_size: [560.0, 420.0],
        },
        app::Weather::new,
    )
}
