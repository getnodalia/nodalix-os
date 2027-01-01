// SPDX-License-Identifier: GPL-3.0-or-later
//! The open windows as the bar and the dock see them: their names, which one is active, and the
//! requests to act on them (wlr-foreign-toplevel-management).

use std::{borrow::Cow, collections::HashMap};

use smithay::{
    desktop::{Space, Window},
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

use crate::{
    State,
    geometry::Snap,
    trust,
    windows::memory,
    workspaces::{Parked, Workspaces},
};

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

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct Changes {
    title: bool,
    app_id: bool,
    state: bool,
}

impl Changes {
    const ALL: Self = Self {
        title: true,
        app_id: true,
        state: true,
    };
}

fn update_text(current: &mut String, text: &str) -> bool {
    if current == text {
        return false;
    }
    current.clear();
    current.push_str(text);
    true
}

impl Details {
    fn name(&self) -> &str {
        if self.title.is_empty() {
            &self.app_id
        } else {
            &self.title
        }
    }

    fn update_names(&mut self, title: &str, app_id: &str) -> Changes {
        Changes {
            title: update_text(&mut self.title, title),
            app_id: update_text(&mut self.app_id, app_id),
            state: false,
        }
    }

    fn refresh(&mut self, window: &Window, minimized: bool) -> Changes {
        let mut changes = with_names(window, |title, app_id| self.update_names(title, app_id));
        let (maximized, fullscreen, activated) =
            window.toplevel().map_or_else(Default::default, |toplevel| {
                let (maximized, fullscreen) =
                    memory(window, |m| (m.snap == Some(Snap::Maximized), m.fullscreen));
                let activated =
                    toplevel.with_pending_state(|s| s.states.contains(Toplevel::Activated));
                (maximized, fullscreen, activated)
            });
        changes.state = self.maximized != maximized
            || self.fullscreen != fullscreen
            || self.minimized != minimized
            || self.activated != activated;
        self.maximized = maximized;
        self.fullscreen = fullscreen;
        self.minimized = minimized;
        self.activated = activated;
        changes
    }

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

struct Listed<W = Window> {
    window: W,
    // None until visited during this pass. A minimized window stays listed.
    minimized: Option<bool>,
    details: Details,
    handles: Vec<ZwlrForeignToplevelHandleV1>,
}

/// The programs that asked for the list, and what they have been told.
#[derive(Default)]
pub struct Toplevels {
    managers: Vec<ZwlrForeignToplevelManagerV1>,
    listed: Vec<Listed>,
    // Smithay keeps the id unique for as long as Listed holds the window.
    positions: HashMap<usize, usize>,
}

pub struct Global;

pub struct Manager;

pub struct Handle(Window);

pub fn announce_global(display: &DisplayHandle) {
    display.create_global::<State, ZwlrForeignToplevelManagerV1, _>(VERSION, Global);
}

impl State {
    /// The name of a window: its title, or the program's if it has none.
    pub fn title_of(&self, window: &Window) -> Cow<'_, str> {
        if let Some(&slot) = self.toplevels.positions.get(&window.id()) {
            return Cow::Borrowed(self.toplevels.listed[slot].details.name());
        }
        // A window can be drawn before its first announcement.
        with_names(window, |title, app_id| {
            Cow::Owned(if title.is_empty() { app_id } else { title }.to_owned())
        })
    }
}

pub fn app_id(window: &Window) -> String {
    with_names(window, |_, app_id| app_id.to_owned())
}

/// Compare metadata while it is borrowed. Release the lock before asking for pending state.
fn with_names<T>(window: &Window, read: impl FnOnce(&str, &str) -> T) -> T {
    let Some(toplevel) = window.toplevel() else {
        return read("", "");
    };
    compositor::with_states(toplevel.wl_surface(), |states| {
        let data = states
            .data_map
            .get::<XdgToplevelSurfaceData>()
            .and_then(|d| d.lock().ok());
        match data {
            Some(data) => read(
                data.title.as_deref().unwrap_or_default(),
                data.app_id.as_deref().unwrap_or_default(),
            ),
            None => read("", ""),
        }
    })
}

fn send(handle: &ZwlrForeignToplevelHandleV1, details: &Details, changes: Changes) {
    if changes.title {
        handle.title(details.title.clone());
    }
    if changes.app_id {
        handle.app_id(details.app_id.clone());
    }
    if changes.state {
        handle.state(details.states());
    }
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
    send(&handle, &listed.details, Changes::ALL);
    listed.handles.push(handle);
}

fn windows_with_minimized<'a>(
    space: &'a Space<Window>,
    minimized: &'a [Parked],
    workspaces: &'a Workspaces<Parked>,
) -> impl Iterator<Item = (&'a Window, bool)> {
    space
        .elements()
        .map(|w| (w, false))
        .chain(minimized.iter().map(|(w, _)| (w, true)))
        .chain(workspaces.parked().map(|(w, _)| (w, false)))
}

impl State {
    /// Every window that has drawn, on any workspace.
    pub fn open_windows(&self) -> impl Iterator<Item = &Window> {
        windows_with_minimized(&self.space, &self.minimized, &self.workspaces).map(|(w, _)| w)
    }

    /// Sends what has changed in the windows since the last turn of the event loop.
    pub fn refresh_toplevels(&mut self) {
        let windows = windows_with_minimized(&self.space, &self.minimized, &self.workspaces)
            .filter(|(w, _)| !crate::windows::installer(w));
        let Toplevels {
            managers,
            listed,
            positions,
        } = &mut self.toplevels;
        let mut active = None;
        reconcile(
            listed,
            positions,
            windows,
            Window::id,
            |entry, minimized, new| {
                let changes = entry.details.refresh(&entry.window, minimized);
                // Keep the panel's menu in sync with the activated toplevel,
                // including while a popup temporarily owns keyboard focus.
                if entry.details.activated
                    && !minimized
                    && !self.lock.locked
                    && self.space.element_location(&entry.window).is_some()
                {
                    active = entry
                        .window
                        .toplevel()
                        .and_then(|t| t.wl_surface().client());
                }
                if new {
                    for manager in managers.iter() {
                        introduce(&self.display_handle, manager, entry);
                    }
                } else if changes != Changes::default() {
                    for handle in &entry.handles {
                        send(handle, &entry.details, changes);
                    }
                }
            },
        );
        self.wallpaper_source
            .publish_active(active, &self.display_handle);
    }
}

/// Keep announcement order even when windows switch workspaces or change stacking order.
/// Only a removal moves other entries, so the index can be reused on steady frames.
fn reconcile<'a, W: Clone + 'a>(
    listed: &mut Vec<Listed<W>>,
    positions: &mut HashMap<usize, usize>,
    windows: impl Iterator<Item = (&'a W, bool)>,
    id: impl Fn(&W) -> usize,
    mut publish: impl FnMut(&mut Listed<W>, bool, bool),
) {
    let mut retained = listed.len();
    let mut seen = 0;
    for (window, minimized) in windows {
        let slot = *positions.entry(id(window)).or_insert_with(|| {
            let slot = listed.len();
            listed.push(Listed {
                window: window.clone(),
                minimized: None,
                details: Details::default(),
                handles: Vec::new(),
            });
            slot
        });
        let presence = &mut listed[slot].minimized;
        if presence.is_none() {
            seen += 1;
        }
        *presence = Some(minimized || *presence == Some(true));
    }
    if seen != listed.len() {
        listed.retain(|entry| {
            if entry.minimized.is_some() {
                return true;
            }
            retained -= 1;
            for handle in &entry.handles {
                handle.closed();
            }
            false
        });
        positions.clear();
        positions.extend(
            listed
                .iter()
                .enumerate()
                .map(|(slot, entry)| (id(&entry.window), slot)),
        );
    }
    for (slot, entry) in listed.iter_mut().enumerate() {
        if let Some(minimized) = entry.minimized.take() {
            publish(entry, minimized, slot >= retained);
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
        if let Some(&slot) = state.toplevels.positions.get(&self.0.id()) {
            state.toplevels.listed[slot]
                .handles
                .retain(|known| known != resource);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_changed_names_are_sent_and_empty_titles_fall_back_to_the_app_id() {
        let mut details = Details::default();
        let initial = details.update_names("Mapa", "os.nodalix.Plan");
        assert!(initial.title && initial.app_id);
        let title = details.title.as_ptr();
        let app_id = details.app_id.as_ptr();
        for _ in 0..64 {
            assert_eq!(
                details.update_names("Mapa", "os.nodalix.Plan"),
                Changes::default()
            );
        }
        assert_eq!(details.name(), "Mapa");
        assert_eq!(details.title.as_ptr(), title);
        assert_eq!(details.app_id.as_ptr(), app_id);
        let changed = details.update_names("", "os.nodalix.Plan");
        assert!(changed.title && !changed.app_id && !changed.state);
        assert_eq!(details.name(), "os.nodalix.Plan");
        let changed = details.update_names("", "");
        assert!(!changed.title && changed.app_id && !changed.state);
        assert_eq!(details.name(), "");
    }

    #[test]
    fn reordering_closing_and_reopening_keep_only_surviving_handles_in_announcement_order() {
        let mut listed = Vec::new();
        let mut positions = HashMap::new();
        let mut sweep = |windows: &[(usize, bool)]| {
            let mut visits = Vec::new();
            reconcile(
                &mut listed,
                &mut positions,
                windows.iter().map(|(w, m)| (w, *m)),
                |w| *w,
                |entry, minimized, new| {
                    visits.push((entry.window, minimized, new));
                    if new {
                        assert!(entry.details.title.is_empty());
                        entry.details.title = entry.window.to_string();
                    } else {
                        assert_eq!(entry.details.title, entry.window.to_string());
                    }
                },
            );
            assert_eq!(listed.len(), positions.len());
            for (slot, entry) in listed.iter().enumerate() {
                assert_eq!(positions[&entry.window], slot);
            }
            visits
        };
        assert_eq!(
            sweep(&[(4, false), (2, true), (9, false)]),
            [(4, false, true), (2, true, true), (9, false, true)]
        );
        // Stacking order changes. A window in transition must only be sent once.
        assert_eq!(
            sweep(&[(9, true), (2, false), (9, false), (4, false)]),
            [(4, false, false), (2, false, false), (9, true, false)]
        );
        assert_eq!(
            sweep(&[(5, false), (9, false), (4, true)]),
            [(4, true, false), (9, false, false), (5, false, true)]
        );
        assert!(sweep(&[]).is_empty());
        assert_eq!(sweep(&[(2, false)]), [(2, false, true)]);
    }

    #[test]
    fn steady_frames_need_one_lookup_and_no_window_clones_per_window() {
        use std::cell::Cell;
        struct Key<'a>(usize, &'a Cell<usize>);
        impl Clone for Key<'_> {
            fn clone(&self) -> Self {
                self.1.set(self.1.get() + 1);
                Self(self.0, self.1)
            }
        }

        let clones = Cell::new(0);
        let windows: Vec<_> = (0..512).map(|i| Key(i, &clones)).collect();
        let mut listed = Vec::new();
        let mut positions = HashMap::new();
        for pass in 0..3 {
            let lookups = Cell::new(0);
            let mut visits = 0;
            reconcile(
                &mut listed,
                &mut positions,
                windows.iter().map(|w| (w, w.0 % 2 == pass)),
                |w| {
                    lookups.set(lookups.get() + 1);
                    w.0
                },
                |_, _, new| {
                    visits += 1;
                    assert_eq!(new, pass == 0);
                },
            );
            assert_eq!(visits, windows.len());
            assert_eq!(lookups.get(), windows.len());
            assert_eq!(clones.get(), windows.len());
        }
    }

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
