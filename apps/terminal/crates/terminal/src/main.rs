// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodalix Terminal: shells in tabs and splits.

mod app;
mod i18n;
#[cfg(test)]
mod tests;
mod view;

use std::process::ExitCode;

use nodalix_nui::{desktop, Spec, Start};
use terminal_core::parse_args;

pub const APP_ID: &str = "os.nodalix.Terminal";

fn main() -> ExitCode {
    nodalix_nui::adopt_locale();
    let words = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned());
    let launch = match parse_args(words) {
        Ok(launch) => launch,
        Err(error) => {
            eprintln!("nodalix-terminal: {error}");
            return ExitCode::from(2);
        }
    };
    // What was asked, from where, as one word: for this window or for the one running.
    let asked = launch.encode(std::env::current_dir().ok().as_deref());
    if launch.new_tab && desktop::tell_running(APP_ID, std::slice::from_ref(&asked)) {
        return ExitCode::SUCCESS;
    }
    nodalix_nui::run_with(
        Spec {
            app_id: APP_ID,
            title: i18n::tr("Terminal"),
            size: [900.0, 560.0],
            min_size: [360.0, 200.0],
        },
        Start {
            apart: true,
            clipboard_keys: false,
        },
        vec![asked],
        app::Terminal::new,
    )
}
