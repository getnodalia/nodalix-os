//! Nodalix Calculator.

mod app;
mod converter;
mod i18n;
mod keys;
#[cfg(test)]
mod tests;

use std::process::ExitCode;

use nodalix_nui::Spec;

const APP_ID: &str = "os.nodalix.Calculator";

fn main() -> ExitCode {
    nodalix_nui::run(
        Spec {
            app_id: APP_ID,
            title: i18n::tr("Calculator"),
            size: [380.0, 620.0],
            min_size: [320.0, 480.0],
        },
        app::Calculator::new,
    )
}
