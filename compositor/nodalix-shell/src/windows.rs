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
    info: Info,
}

/// Keep only fields received since the last Done. A title change never
/// duplicates the application id and a state change copies neither string.
#[derive(Default)]
struct Info {
    window: Window,
    minimized: bool,
    /// The revision of the first Done identifies this lifetime, even after
    /// the compositor recycles a protocol id.
    token: Option<u64>,
    title: Option<String>,
    app_id: Option<String>,
    state: Option<(bool, bool)>,
}

impl Info {
    fn visible(&self) -> Option<(u64, &Window, bool)> {
        Some((self.token?, &self.window, self.minimized))
    }

    /// Return true only if a published result changed.
    fn event(&mut self, event: handle::Event, revision: &mut u64) -> bool {
        match event {
            handle::Event::Title { title } => self.title = Some(title),
            handle::Event::AppId { app_id } => self.app_id = Some(app_id),
            handle::Event::State { state } => {
                self.state = Some((
                    is_active(&state),
                    contains(&state, handle::State::Minimized),
                ));
            }
            handle::Event::Closed if self.token.take().is_some() => {
                *revision += 1;
                return true;
            }
            handle::Event::Done => {
                let mut changed = self.token.is_none();
                if let Some(title) = self.title.take()
                    && title != self.window.title
                {
                    self.window.title = title;
                    changed = true;
                }
                if let Some(app_id) = self.app_id.take()
                    && app_id != self.window.app_id
                {
                    self.window.app_id = app_id;
                    changed = true;
                }
                if let Some((active, minimized)) = self.state.take()
                    && (active, minimized) != (self.window.active, self.minimized)
                {
                    if active && !self.window.active {
                        self.window.used = *revision + 1;
                    }
                    self.window.active = active;
                    self.minimized = minimized;
                    changed = true;
                }
                if changed {
                    *revision += 1;
                    self.token.get_or_insert(*revision);
                }
                return changed;
            }
            _ => {}
        }
        false
    }
}

#[derive(Default)]
pub struct Windows {
    open: Vec<Open>,
    available: bool,
    revision: u64,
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

/// The protocol sends native-endian, four-byte state codes.
fn contains(states: &[u8], wanted: handle::State) -> bool {
    states
        .as_chunks::<4>()
        .0
        .iter()
        .any(|&bytes| u32::from_ne_bytes(bytes) == wanted as u32)
}

fn is_active(states: &[u8]) -> bool {
    contains(states, handle::State::Activated)
}

impl Windows {
    /// Asks for the list. A compositor without it just leaves the part without windows.
    pub fn bind<A: HasWindows>(globals: &GlobalList, queue: &QueueHandle<Host<A>>) -> Self {
        let manager: Result<ZwlrForeignToplevelManagerV1, _> =
            globals.bind(queue, 1..=3, ManagerData);
        if let Err(error) = manager {
            tracing::warn!(%error, "the compositor does not list its windows");
            return Self::default();
        }
        Self {
            available: true,
            revision: 1,
            ..Self::default()
        }
    }

    /// A bound, empty list is different from a missing or stopped manager.
    pub fn available(&self) -> bool {
        self.available
    }

    /// Invalidate a search index only on published changes.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Complete snapshots in opening order. The last field is minimisation.
    pub fn visible(&self) -> impl Iterator<Item = (u64, &Window, bool)> {
        self.open.iter().filter_map(|open| open.info.visible())
    }

    /// The windows, in the order they opened.
    pub fn list(&self) -> Vec<Window> {
        self.visible()
            .map(|(_, window, _)| window.clone())
            .collect()
    }

    /// Search results can outlive a handle or even a reused protocol id.
    pub fn activate_exact(&self, token: u64, seat: &wl_seat::WlSeat) -> bool {
        let Some(open) = self.open.iter().find(|open| open.info.token == Some(token)) else {
            return false;
        };
        if !self.available || !open.handle.is_alive() || !seat.is_alive() {
            return false;
        }
        // The launcher may exit in this frame, before the next event-loop flush.
        let Some(backend) = open.handle.backend().upgrade() else {
            return false;
        };
        open.handle
            .send_request(handle::Request::Activate { seat: seat.clone() })
            .is_ok()
            && backend.flush().is_ok()
    }

    fn finished(&mut self) {
        self.available = false;
        self.revision += 1;
        for open in self.open.drain(..) {
            open.handle.destroy();
        }
    }

    /// Only minimize the same, still active window the user clicked.
    pub fn minimize(&self, id: u32) {
        if let Some(open) = self.open.iter().find(|open| {
            open.info
                .visible()
                .is_some_and(|(_, window, _)| window.id == id && window.active)
        }) {
            open.handle.set_minimized();
        }
    }

    pub fn activate(&self, id: u32, seat: &wl_seat::WlSeat) {
        if let Some(open) = self.open.iter().find(|open| {
            open.info
                .visible()
                .is_some_and(|(_, window, _)| window.id == id)
        }) {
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
        let windows = host.app.windows();
        match event {
            manager::Event::Toplevel { toplevel } => {
                let id = toplevel.id().protocol_id();
                windows.open.push(Open {
                    handle: toplevel,
                    info: Info {
                        window: Window {
                            id,
                            ..Window::default()
                        },
                        ..Info::default()
                    },
                });
            }
            manager::Event::Finished => {
                windows.finished();
                host.redraw();
            }
            _ => {}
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
        let windows = host.app.windows();
        let Some(at) = windows.open.iter().position(|open| open.handle == *proxy) else {
            return;
        };
        let closed = matches!(event, handle::Event::Closed);
        let changed = windows.open[at].info.event(event, &mut windows.revision);
        if closed {
            windows.open.remove(at);
            proxy.destroy();
        }
        if changed {
            host.redraw();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn title(text: &str) -> handle::Event {
        handle::Event::Title { title: text.into() }
    }

    fn state(value: handle::State) -> handle::Event {
        handle::Event::State {
            state: (value as u32).to_ne_bytes().to_vec(),
        }
    }

    #[test]
    fn only_a_complete_changed_batch_invalidates_the_search() {
        let mut info = Info::default();
        let mut revision = 1;
        assert!(!info.event(title("Mapa"), &mut revision));
        assert!(!info.event(
            handle::Event::AppId {
                app_id: "os.nodalix.Plan".into()
            },
            &mut revision
        ));
        assert!(!info.event(state(handle::State::Activated), &mut revision));
        assert!(info.visible().is_none());
        assert_eq!(revision, 1);
        assert!(info.event(handle::Event::Done, &mut revision));
        let (token, window, minimized) = info.visible().unwrap();
        assert_eq!(window.name(), "Mapa");
        assert_eq!(window.app_id, "os.nodalix.Plan");
        assert!(window.active && !minimized);
        let used = window.used;
        let name = window.title.as_ptr();
        assert!(!info.event(title("Cambio provisional"), &mut revision));
        assert_eq!(info.visible().unwrap().1.name(), "Mapa");
        assert!(!info.event(title("Mapa"), &mut revision));
        assert!(!info.event(state(handle::State::Activated), &mut revision));
        assert!(!info.event(handle::Event::Done, &mut revision));
        assert_eq!(revision, 2);
        assert_eq!(info.window.title.as_ptr(), name);
        assert!(!info.event(state(handle::State::Minimized), &mut revision));
        assert!(!info.visible().unwrap().2);
        assert!(info.event(handle::Event::Done, &mut revision));
        let (now, window, minimized) = info.visible().unwrap();
        assert_eq!(token, now);
        assert!(minimized && !window.active);
        assert_eq!(window.used, used);
        assert_eq!(window.title.as_ptr(), name);
        assert_eq!(revision, 3);
    }

    #[test]
    fn closing_before_done_or_reusing_an_id_never_retargets_a_selection() {
        let mut revision = 1;
        let announced = || Info {
            window: Window {
                id: 17,
                ..Window::default()
            },
            ..Info::default()
        };
        let mut incomplete = announced();
        incomplete.event(title("Pendiente"), &mut revision);
        assert!(!incomplete.event(handle::Event::Closed, &mut revision));
        assert!(incomplete.visible().is_none());
        assert_eq!(revision, 1);

        let mut first = announced();
        assert!(first.event(handle::Event::Done, &mut revision));
        let (selected, window, _) = first.visible().unwrap();
        let id = window.id;
        first.event(title("Sin publicar"), &mut revision);
        assert!(first.event(handle::Event::Closed, &mut revision));
        assert!(first.visible().is_none());
        let mut replacement = announced();
        assert!(replacement.event(handle::Event::Done, &mut revision));
        let (new, window, _) = replacement.visible().unwrap();
        assert_eq!(window.id, id);
        assert_ne!(selected, new);
        assert_eq!(revision, 4);
    }

    #[test]
    fn losing_an_empty_manager_also_invalidates_the_window_filter() {
        assert!(!Windows::default().available());
        let mut windows = Windows {
            available: true,
            revision: 1,
            ..Windows::default()
        };
        assert!(windows.available());
        assert_eq!(windows.visible().count(), 0);
        let before = windows.revision();
        windows.finished();
        assert!(!windows.available());
        assert_ne!(before, windows.revision());
        assert!(windows.list().is_empty());
    }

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
