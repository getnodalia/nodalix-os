// SPDX-License-Identifier: GPL-3.0-or-later
//! The compositor confirms the setting on this same Wayland connection.
use crate::Host;
use nodalix_shell::toolkit::{
    dispatch2::Dispatch2,
    reexports::client::{self as wayland_client, Connection, QueueHandle, globals::GlobalList},
};

mod __interfaces {
    wayland_scanner::generate_interfaces!("../data/nodalix-mosaic-v1.xml");
}
use __interfaces::*;
wayland_scanner::generate_client_code!("../data/nodalix-mosaic-v1.xml");

use nodalix_mosaic_v1::{Event, NodalixMosaicV1};

struct Listener;

#[derive(Default)]
pub struct Mosaic(Option<NodalixMosaicV1>);

impl Mosaic {
    pub fn bind(globals: &GlobalList, queue: &QueueHandle<Host>) -> Self {
        Self(globals.bind(queue, 1..=1, Listener).ok())
    }

    pub fn set(&self, enabled: bool) {
        if let Some(handle) = &self.0 {
            handle.set_enabled(u32::from(enabled));
        }
    }
}

impl Dispatch2<NodalixMosaicV1, Host> for Listener {
    fn event(
        &self,
        host: &mut Host,
        _: &NodalixMosaicV1,
        event: Event,
        _: &Connection,
        _: &QueueHandle<Host>,
    ) {
        match event {
            Event::State { enabled } => {
                let active = Some(enabled == 1);
                if host.app.status.mosaic != active {
                    host.app.status.mosaic = active;
                    host.redraw();
                }
            }
        }
    }
}
