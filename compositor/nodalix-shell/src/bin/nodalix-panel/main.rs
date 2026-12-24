// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodalix's top bar. A program of its own on the layer-shell protocol, so that if it fails the
//! session and its windows stay.

mod bar;
mod clock;
mod windows;
mod workspaces;

use std::{process::Command, time::Duration};

use nodalia_theme::Palette;
use nodalix_shell::{
    host::{self, App, Surface},
    toolkit::{
        reexports::client::{QueueHandle, globals::GlobalList, protocol::wl_seat},
        shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer},
    },
};

use crate::{bar::Click, windows::Windows, workspaces::WorkspaceList};

type Host = host::Host<Panel>;

struct Panel {
    spanish: bool,
    windows: Windows,
    workspaces: WorkspaceList,
}

impl Panel {
    fn bind(globals: &GlobalList, queue: &QueueHandle<Host>) -> Self {
        Self {
            spanish: clock::spanish(|name| std::env::var(name).ok()),
            windows: Windows::bind(globals, queue),
            workspaces: WorkspaceList::bind(globals, queue),
        }
    }
}

/// Starts the application view. The engine closes it if one is already open.
fn open_apps() {
    let beside = std::env::current_exe().map(|own| own.with_file_name("nodalix-launcher"));
    let child = beside.and_then(|program| Command::new(program).spawn());
    match child {
        // Waiting on a thread keeps closed views from lingering as zombies.
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(error) => tracing::warn!(%error, "could not open the applications"),
    }
}

impl App for Panel {
    fn ui(&mut self, ui: &mut egui::Ui, palette: &Palette, seat: Option<&wl_seat::WlSeat>) -> bool {
        let time = clock::label(chrono::Local::now().naive_local(), self.spanish);
        let clicked = bar::draw(
            ui,
            palette,
            &self.workspaces.active(),
            &self.windows.entries(),
            &time,
        );
        match clicked {
            Some(Click::Apps) => open_apps(),
            Some(Click::Window(id)) => {
                if let Some(seat) = seat {
                    self.windows.activate(id, seat);
                }
            }
            Some(Click::Workspace(position)) => self.workspaces.activate(position),
            None => {}
        }
        true
    }

    fn next_change(&self) -> Option<Duration> {
        Some(clock::until_next_minute(chrono::Local::now().naive_local()))
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let filter =
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let surface = Surface {
        namespace: "panel",
        layer: Layer::Top,
        anchor: Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
        height: bar::HEIGHT,
        exclusive_zone: bar::HEIGHT as i32,
        keyboard: KeyboardInteractivity::None,
    };
    host::run(surface, Panel::bind)
}
