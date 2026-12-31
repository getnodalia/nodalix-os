// SPDX-License-Identifier: GPL-3.0-or-later
//! The open windows as the bar and the dock see them: their names, which one is active, and the
//! requests to act on them (wlr-foreign-toplevel-management).

use smithay::{
    desktop::Window,
    reexports::{
        wayland_protocols::xdg::shell::server::xdg_toplevel::State as Toplevel,
        wayland_protocols_wlr::foreign_toplevel::v1::server::{
            zwlr_foreign_toplevel_handle_v1::{self as handle, ZwlrForeignToplevelHandleV1},
            zwlr_foreign_toplevel_manager_v1::{self as manager, ZwlrForeignToplevelManagerV1},
        },
        wayland_server::{Client, DataInit, DisplayHandle, New, Resource, backend::ClientId},
    },
    wayland::{Dispatch2, GlobalDispatch2, compositor, shell::xdg::XdgToplevelSurfaceData},
};

use crate::{State, geometry::Snap, trust, windows::memory};

/// The newest version of the protocol this speaks.
const VERSION: u32 = 3;

/// What is told about one window.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Details {
    title: String,
    app_id: String,
    maximized: bool,
    fullscreen: bool,
    minimized: bool,
    activated: bool,
}

impl Details {
    /// The `state` event's list: numbers of the protocol's enum, in the machine's byte order.
    fn states(&self) -> Vec<u8> {
        [
            (self.maximized, handle::State::Maximized),
            (self.activated, handle::State::Activated),
            (self.minimized, handle::State::Minimized),
            (self.fullscreen, handle::State::Fullscreen),
        ]
        .into_iter()
        .filter(|(on, _)| *on)
        .flat_map(|(_, state)| u32::from(state).to_ne_bytes())
        .collect()
    }
}

struct Listed {
    window: Window,
    details: Details,
    handles: Vec<ZwlrForeignToplevelHandleV1>,
}

/// The programs that asked for the list, and what they have been told.
#[derive(Default)]
pub struct Toplevels {
    managers: Vec<ZwlrForeignToplevelManagerV1>,
    listed: Vec<Listed>,
}

pub struct Global;

pub struct Manager;

pub struct Handle(Window);

pub fn announce_global(display: &DisplayHandle) {
    display.create_global::<State, ZwlrForeignToplevelManagerV1, _>(VERSION, Global);
}

impl State {
    /// The name of a window: its title, or the program's if it has none.
    pub fn title_of(&self, window: &Window) -> String {
        let details = details(window);
        if details.title.is_empty() {
            details.app_id
        } else {
            details.title
        }
    }
}

pub fn app_id(window: &Window) -> String {
    details(window).app_id
}

fn details(window: &Window) -> Details {
    let Some(toplevel) = window.toplevel() else {
        return Details::default();
    };
    let (title, app_id) = compositor::with_states(toplevel.wl_surface(), |states| {
        states
            .data_map
            .get::<XdgToplevelSurfaceData>()
            .and_then(|data| {
                data.lock()
                    .ok()
                    .map(|data| (data.title.clone(), data.app_id.clone()))
            })
            .unwrap_or_default()
    });
    let (maximized, fullscreen) =
        memory(window, |m| (m.snap == Some(Snap::Maximized), m.fullscreen));
    Details {
        title: title.unwrap_or_default(),
        app_id: app_id.unwrap_or_default(),
        maximized,
        fullscreen,
        minimized: false,
        activated: toplevel.with_pending_state(|s| s.states.contains(Toplevel::Activated)),
    }
}

fn send(handle: &ZwlrForeignToplevelHandleV1, details: &Details) {
    handle.title(details.title.clone());
    handle.app_id(details.app_id.clone());
    handle.state(details.states());
    handle.done();
}

/// Creates a window's handle for one program and tells it what there is to know.
fn introduce(display: &DisplayHandle, manager: &ZwlrForeignToplevelManagerV1, listed: &mut Listed) {
    let Some(client) = manager.client() else {
        return;
    };
    let created = client.create_resource::<ZwlrForeignToplevelHandleV1, _, State>(
        display,
        manager.version(),
        Handle(listed.window.clone()),
    );
    let Ok(handle) = created else {
        return;
    };
    manager.toplevel(&handle);
    send(&handle, &listed.details);
    listed.handles.push(handle);
}

impl State {
    /// Every window that has drawn, on any workspace.
    pub fn open_windows(&self) -> impl Iterator<Item = &Window> {
        self.space
            .elements()
            .chain(self.minimized.iter().map(|(window, _)| window))
            .chain(self.workspaces.parked().map(|(window, _)| window))
    }

    /// Sends what has changed in the windows since the last turn of the event loop.
    pub fn refresh_toplevels(&mut self) {
        let windows: Vec<Window> = self
            .open_windows()
            .filter(|w| !crate::windows::installer(w))
            .cloned()
            .collect();
        self.toplevels.listed.retain(|listed| {
            let open = windows.contains(&listed.window);
            if !open {
                for handle in &listed.handles {
                    handle.closed();
                }
            }
            open
        });
        for window in &windows {
            let mut now = details(window);
            now.minimized = self.minimized.iter().any(|(w, _)| w == window);
            let known = self
                .toplevels
                .listed
                .iter_mut()
                .find(|listed| listed.window == *window);
            match known {
                Some(listed) if listed.details != now => {
                    listed.details = now;
                    for handle in &listed.handles {
                        send(handle, &listed.details);
                    }
                }
                Some(_) => {}
                None => {
                    let mut listed = Listed {
                        window: window.clone(),
                        details: now,
                        handles: Vec::new(),
                    };
                    for manager in &self.toplevels.managers {
                        introduce(&self.display_handle, manager, &mut listed);
                    }
                    self.toplevels.listed.push(listed);
                }
            }
        }
    }
}

impl GlobalDispatch2<ZwlrForeignToplevelManagerV1, State> for Global {
    fn can_view(&self, client: &Client) -> bool {
        trust::of_the_shell(client)
    }

    fn bind(
        &self,
        state: &mut State,
        display: &DisplayHandle,
        _client: &Client,
        resource: New<ZwlrForeignToplevelManagerV1>,
        data_init: &mut DataInit<'_, State>,
    ) {
        let manager = data_init.init(resource, Manager);
        for listed in &mut state.toplevels.listed {
            introduce(display, &manager, listed);
        }
        state.toplevels.managers.push(manager);
    }
}

impl Dispatch2<ZwlrForeignToplevelManagerV1, State> for Manager {
    fn request(
        &self,
        state: &mut State,
        _client: &Client,
        resource: &ZwlrForeignToplevelManagerV1,
        request: manager::Request,
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, State>,
    ) {
        if let manager::Request::Stop = request {
            resource.finished();
            state.toplevels.managers.retain(|known| known != resource);
        }
    }

    fn destroyed(
        &self,
        state: &mut State,
        _client: ClientId,
        resource: &ZwlrForeignToplevelManagerV1,
    ) {
        state.toplevels.managers.retain(|known| known != resource);
    }
}

impl Dispatch2<ZwlrForeignToplevelHandleV1, State> for Handle {
    fn request(
        &self,
        state: &mut State,
        _client: &Client,
        _resource: &ZwlrForeignToplevelHandleV1,
        request: handle::Request,
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, State>,
    ) {
        let window = &self.0;
        // The window may have closed while the request was on its way.
        if !state.open_windows().any(|open| open == window) {
            return;
        }
        let on_screen = state.space.elements().any(|open| open == window);
        match request {
            handle::Request::Activate { .. } => {
                state.close_overview();
                state.focus(Some(window));
            }
            handle::Request::Close => state.close(window),
            handle::Request::UnsetMinimized if state.minimized.iter().any(|(w, _)| w == window) => {
                state.focus(Some(window));
            }
            // The rest changes where a window is, which needs it on screen.
            _ if !on_screen => {}
            handle::Request::SetMaximized => state.snap(window, Snap::Maximized),
            handle::Request::SetFullscreen { .. } => state.set_fullscreen(window, true),
            handle::Request::UnsetFullscreen => state.set_fullscreen(window, false),
            handle::Request::UnsetMaximized => state.restore(window),
            handle::Request::SetMinimized => state.minimize(window),
            _ => {}
        }
    }

    fn destroyed(
        &self,
        state: &mut State,
        _client: ClientId,
        resource: &ZwlrForeignToplevelHandleV1,
    ) {
        for listed in &mut state.toplevels.listed {
            listed.handles.retain(|known| known != resource);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_minimized_window_is_still_listed() {
        let details = Details {
            minimized: true,
            ..Details::default()
        };
        assert_eq!(details.states(), 1u32.to_ne_bytes());
    }

    #[test]
    fn the_state_list_holds_only_what_is_on() {
        let details = Details {
            maximized: true,
            activated: true,
            ..Details::default()
        };
        let numbers: Vec<u32> = details
            .states()
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(u32::from_ne_bytes)
            .collect();
        assert_eq!(numbers, [0, 2]);
        assert!(Details::default().states().is_empty());
    }
}
