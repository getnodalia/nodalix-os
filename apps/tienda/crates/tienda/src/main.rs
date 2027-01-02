//! Nodalix Store: every app in one place, to install, open and keep up to date. The Nodalia
//! suite, Flathub, official apps of other makers and web apps, over NXPM.

mod app;
mod cards;
mod detail;
mod home;
mod i18n;
mod launcher;
mod nxpm;
mod pictures;
mod search_provider;
mod service;
#[cfg(test)]
mod tests;

use std::process::ExitCode;

use nodalix_nui::Spec;

const APP_ID: &str = "os.nodalix.Store";

fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("--search-provider") {
        return search_provider::run();
    }
    nodalix_nui::run(
        Spec {
            app_id: APP_ID,
            title: i18n::tr("Store"),
            size: [1120.0, 760.0],
            min_size: [720.0, 480.0],
        },
        app::Store::new,
    )
}
