// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodalix's application view. It opens over the windows, launches one thing and leaves.

mod apps;
mod grid;
mod icons;

use std::{os::unix::process::CommandExt, path::PathBuf, process::Command};

use nodalia_theme::Palette;
use nodalix_shell::{
    host::{self, App, Surface},
    theme,
    toolkit::{
        reexports::client::protocol::wl_seat,
        shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer},
    },
};

use crate::{
    apps::Entry,
    grid::{Grid, Outcome},
};

struct Launcher {
    list: Vec<Entry>,
    grid: Grid,
    data_dirs: Vec<PathBuf>,
    themes: Vec<String>,
}

impl Launcher {
    fn new() -> Self {
        let data_dirs = apps::data_dirs(|name| std::env::var(name).ok());
        let language = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()))
            .unwrap_or_default();
        Self {
            list: apps::scan(&data_dirs, &language),
            grid: Grid::default(),
            themes: icons::themes(theme::setting("icon-theme"), &data_dirs),
            data_dirs,
        }
    }
}

/// Starts a program that lives on after the view has closed.
fn launch(exec: &[String]) {
    let Some((program, arguments)) = exec.split_first() else {
        return;
    };
    if let Err(error) = Command::new(program)
        .args(arguments)
        .process_group(0)
        .spawn()
    {
        tracing::warn!(program, %error, "could not start");
    }
}

impl App for Launcher {
    fn ui(&mut self, ui: &mut egui::Ui, palette: &Palette, _: Option<&wl_seat::WlSeat>) -> bool {
        let (data_dirs, themes) = (&self.data_dirs, &self.themes);
        let mut draw = |entry: &Entry, side: u32| {
            let file = icons::find(entry.icon.as_deref()?, data_dirs, themes)?;
            icons::render(&file, side)
        };
        match self.grid.show(ui, palette, &self.list, &mut draw) {
            Outcome::Stay => true,
            Outcome::Close => false,
            Outcome::Launch(position) => {
                if let Some(entry) = self.list.get(position) {
                    launch(&entry.exec);
                }
                false
            }
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let filter =
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let surface = Surface {
        // The engine knows the view by this name: there is only ever one.
        namespace: "launcher",
        layer: Layer::Overlay,
        anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
        height: 0,
        // Below the bar, not under it.
        exclusive_zone: 0,
        keyboard: KeyboardInteractivity::Exclusive,
    };
    host::run(surface, |_, _| Launcher::new())
}
