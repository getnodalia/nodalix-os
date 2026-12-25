// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodalix's top bar. A program of its own on the layer-shell protocol, so that if it fails the
//! session and its windows stay.

mod bar;
mod clock;
mod workspaces;

use std::{path::Path, time::Duration};

use nodalia_theme::Palette;
use nodalix_shell::{
    battery,
    host::{self, App, Surface},
    toolkit::{
        reexports::client::{QueueHandle, globals::GlobalList, protocol::wl_seat},
        shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer},
    },
    windows::{HasWindows, Windows},
};

use crate::{bar::Click, workspaces::WorkspaceList};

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

impl HasWindows for Panel {
    fn windows(&mut self) -> &mut Windows {
        &mut self.windows
    }
}

impl App for Panel {
    const LASTS: bool = true;

    fn ui(&mut self, ui: &mut egui::Ui, palette: &Palette, seat: Option<&wl_seat::WlSeat>) -> bool {
        let time = clock::label(chrono::Local::now().naive_local(), self.spanish);
        let windows: Vec<bar::Entry> = self
            .windows
            .list()
            .into_iter()
            .map(|window| bar::Entry {
                id: window.id,
                name: window.name(),
                active: window.active,
            })
            .collect();
        let battery = battery::battery(Path::new(battery::SUPPLIES));
        let clicked = bar::draw(
            ui,
            palette,
            &self.workspaces.active(),
            &windows,
            &time,
            battery,
        );
        match clicked {
            Some(Click::Apps) => nodalix_shell::open_view("nodalix-launcher"),
            Some(Click::Quick) => nodalix_shell::open_view("nodalix-quick"),
            Some(Click::Clock) => nodalix_shell::open_view("nodalix-clock"),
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
        width: 0,
        height: bar::HEIGHT,
        margin_bottom: 0,
        exclusive_zone: bar::HEIGHT as i32,
        keyboard: KeyboardInteractivity::None,
    };
    host::run_everywhere(surface, Panel::bind)
}
