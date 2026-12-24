// SPDX-License-Identifier: GPL-3.0-or-later
//! The open windows, as the compositor tells them (wlr-foreign-toplevel-management).

use std::sync::Arc;

use nodalix_shell::toolkit::{
    dispatch2::Dispatch2,
    reexports::client::{
        Connection, Proxy, QueueHandle, backend::ObjectData, globals::GlobalList, protocol::wl_seat,
    },
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::{self as handle, ZwlrForeignToplevelHandleV1},
    zwlr_foreign_toplevel_manager_v1::{self as manager, ZwlrForeignToplevelManagerV1},
};

use crate::{Host, bar::Entry};

pub struct ManagerData;

pub struct HandleData;

#[derive(Clone, Default)]
struct Told {
    title: String,
    app_id: String,
    active: bool,
}

struct Open {
    handle: ZwlrForeignToplevelHandleV1,
    /// What has arrived, and what was complete at the last `done`.
    next: Told,
    shown: Option<Told>,
}

#[derive(Default)]
pub struct Windows {
    open: Vec<Open>,
}

/// What a window is called: its title, or its program if it has none.
fn name(title: &str, app_id: &str) -> String {
    let title = title.trim();
    if !title.is_empty() {
        return title.to_owned();
    }
    let program = app_id.rsplit('.').next().unwrap_or_default().trim();
    if program.is_empty() {
        "Ventana".to_owned()
    } else {
        program.to_owned()
    }
}

/// The `state` event's list holds whether the window is the active one.
fn is_active(states: &[u8]) -> bool {
    states.chunks_exact(4).any(|bytes| {
        u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
            == handle::State::Activated as u32
    })
}

impl Windows {
    /// Asks for the list. A compositor without it just leaves the bar without windows.
    pub fn bind(globals: &GlobalList, queue: &QueueHandle<Host>) -> Self {
        let manager: Result<ZwlrForeignToplevelManagerV1, _> =
            globals.bind(queue, 1..=3, ManagerData);
        if let Err(error) = manager {
            tracing::warn!(%error, "the compositor does not list its windows");
        }
        Self::default()
    }

    pub fn entries(&self) -> Vec<Entry> {
        self.open
            .iter()
            .filter_map(|open| {
                let told = open.shown.as_ref()?;
                Some(Entry {
                    id: open.handle.id().protocol_id(),
                    name: name(&told.title, &told.app_id),
                    active: told.active,
                })
            })
            .collect()
    }

    pub fn activate(&self, id: u32, seat: &wl_seat::WlSeat) {
        if let Some(open) = self
            .open
            .iter()
            .find(|open| open.handle.id().protocol_id() == id)
        {
            open.handle.activate(seat);
        }
    }
}

impl Dispatch2<ZwlrForeignToplevelManagerV1, Host> for ManagerData {
    fn event(
        &self,
        host: &mut Host,
        _: &ZwlrForeignToplevelManagerV1,
        event: manager::Event,
        _: &Connection,
        _: &QueueHandle<Host>,
    ) {
        if let manager::Event::Toplevel { toplevel } = event {
            host.app.windows.open.push(Open {
                handle: toplevel,
                next: Told::default(),
                shown: None,
            });
        }
    }

    fn event_created_child(_opcode: u16, queue: &QueueHandle<Host>) -> Arc<dyn ObjectData> {
        queue.make_data::<ZwlrForeignToplevelHandleV1, _>(HandleData)
    }
}

impl Dispatch2<ZwlrForeignToplevelHandleV1, Host> for HandleData {
    fn event(
        &self,
        host: &mut Host,
        proxy: &ZwlrForeignToplevelHandleV1,
        event: handle::Event,
        _: &Connection,
        _: &QueueHandle<Host>,
    ) {
        if let handle::Event::Closed = event {
            host.app.windows.open.retain(|open| open.handle != *proxy);
            proxy.destroy();
            host.redraw();
            return;
        }
        let Some(open) = host
            .app
            .windows
            .open
            .iter_mut()
            .find(|open| open.handle == *proxy)
        else {
            return;
        };
        match event {
            handle::Event::Title { title } => open.next.title = title,
            handle::Event::AppId { app_id } => open.next.app_id = app_id,
            handle::Event::State { state } => open.next.active = is_active(&state),
            handle::Event::Done => {
                open.shown = Some(open.next.clone());
                host.redraw();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_without_a_title_is_called_after_its_program() {
        assert_eq!(name("Notas", "os.nodalix.Notas"), "Notas");
        assert_eq!(name("  ", "os.nodalix.Notas"), "Notas");
        assert_eq!(name("", ""), "Ventana");
    }

    #[test]
    fn the_active_window_is_read_from_the_state_list() {
        let states: Vec<u8> = [0u32, 2].iter().flat_map(|n| n.to_ne_bytes()).collect();
        assert!(is_active(&states));
        assert!(!is_active(&0u32.to_ne_bytes()));
        assert!(!is_active(&[]));
    }
}
