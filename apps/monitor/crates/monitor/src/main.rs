//! Nodalix System Monitor.

mod app;
mod disks;
mod graph;
mod i18n;
mod icons;
mod processes;
mod resources;
mod sampler;
#[cfg(test)]
mod tests;

use std::process::ExitCode;

use nodalix_nui::Spec;

const APP_ID: &str = "os.nodalix.Monitor";

fn main() -> ExitCode {
    nodalix_nui::run(
        Spec {
            app_id: APP_ID,
            title: i18n::tr("System Monitor"),
            size: [960.0, 720.0],
            min_size: [800.0, 480.0],
        },
        app::Monitor::new,
    )
}
