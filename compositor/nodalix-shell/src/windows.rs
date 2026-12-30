// SPDX-License-Identifier: GPL-3.0-or-later
//! The open windows, as the compositor tells them (wlr-foreign-toplevel-management).

use std::sync::Arc;

use smithay_client_toolkit::{
    dispatch2::Dispatch2,
    reexports::client::{
        Connection, Proxy, QueueHandle, backend::ObjectData, globals::GlobalList, protocol::wl_seat,
    },
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::{self as handle, ZwlrForeignToplevelHandleV1},
    zwlr_foreign_toplevel_manager_v1::{self as manager, ZwlrForeignToplevelManagerV1},
};

use crate::host::{App, Host};

pub struct ManagerData;

pub struct HandleData;

/// A part of the shell that keeps the list of open windows.
pub trait HasWindows: App {
    fn windows(&mut self) -> &mut Windows;
}

/// An open window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Window {
    pub id: u32,
    pub title: String,
    pub app_id: String,
    pub active: bool,
    /// Higher the more recently it was the active one; 0 if it never was.
    pub used: u64,
}

struct Open {
    handle: ZwlrForeignToplevelHandleV1,
    /// What has arrived, and what was complete at the last `done`.
    next: Window,
    shown: Option<Window>,
}

#[derive(Default)]
pub struct Windows {
    open: Vec<Open>,
    activations: u64,
}

impl Window {
    /// What a window is called: its title, or its program if it has none.
    pub fn name(&self) -> String {
        self.display_name().to_owned()
    }

    /// Retained controls can compare the current title without copying it.
    pub fn display_name(&self) -> &str {
        let title = self.title.trim();
        if !title.is_empty() {
            return title;
        }
        let program = self.app_id.rsplit('.').next().unwrap_or_default().trim();
        if program.is_empty() {
            "Ventana"
        } else {
            program
        }
    }
}

/// The `state` event's list holds whether the window is the active one.
fn is_active(states: &[u8]) -> bool {
    states
        .as_chunks::<4>()
        .0
        .iter()
        .any(|&bytes| u32::from_ne_bytes(bytes) == handle::State::Activated as u32)
}

impl Windows {
    /// Asks for the list. A compositor without it just leaves the part without windows.
    pub fn bind<A: HasWindows>(globals: &GlobalList, queue: &QueueHandle<Host<A>>) -> Self {
        let manager: Result<ZwlrForeignToplevelManagerV1, _> =
            globals.bind(queue, 1..=3, ManagerData);
        if let Err(error) = manager {
            tracing::warn!(%error, "the compositor does not list its windows");
        }
        Self::default()
    }

    /// The windows, in the order they opened.
    pub fn list(&self) -> Vec<Window> {
        self.open
            .iter()
            .filter_map(|open| open.shown.clone())
            .collect()
    }

    /// Only minimize the same, still active window the user clicked.
    pub fn minimize(&self, id: u32) {
        if let Some(open) = self.open.iter().find(|open| {
            open.shown
                .as_ref()
                .is_some_and(|window| window.id == id && window.active)
        }) {
            open.handle.set_minimized();
        }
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

impl<A: HasWindows> Dispatch2<ZwlrForeignToplevelManagerV1, Host<A>> for ManagerData {
    fn event(
        &self,
        host: &mut Host<A>,
        _: &ZwlrForeignToplevelManagerV1,
        event: manager::Event,
        _: &Connection,
        _: &QueueHandle<Host<A>>,
    ) {
        if let manager::Event::Toplevel { toplevel } = event {
            let id = toplevel.id().protocol_id();
            host.app.windows().open.push(Open {
                handle: toplevel,
                next: Window {
                    id,
                    ..Window::default()
                },
                shown: None,
            });
        }
    }

    fn event_created_child(_opcode: u16, queue: &QueueHandle<Host<A>>) -> Arc<dyn ObjectData> {
        queue.make_data::<ZwlrForeignToplevelHandleV1, _>(HandleData)
    }
}

impl<A: HasWindows> Dispatch2<ZwlrForeignToplevelHandleV1, Host<A>> for HandleData {
    fn event(
        &self,
        host: &mut Host<A>,
        proxy: &ZwlrForeignToplevelHandleV1,
        event: handle::Event,
        _: &Connection,
        _: &QueueHandle<Host<A>>,
    ) {
        if let handle::Event::Closed = event {
            host.app.windows().open.retain(|open| open.handle != *proxy);
            proxy.destroy();
            host.redraw();
            return;
        }
        let windows = host.app.windows();
        let Some(open) = windows.open.iter_mut().find(|open| open.handle == *proxy) else {
            return;
        };
        match event {
            handle::Event::Title { title } => open.next.title = title,
            handle::Event::AppId { app_id } => open.next.app_id = app_id,
            handle::Event::State { state } => open.next.active = is_active(&state),
            handle::Event::Done => {
                if open.next.active && !open.shown.as_ref().is_some_and(|shown| shown.active) {
                    windows.activations += 1;
                    open.next.used = windows.activations;
                }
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
        let name = |title: &str, app_id: &str| {
            Window {
                title: title.into(),
                app_id: app_id.into(),
                ..Window::default()
            }
            .name()
        };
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
