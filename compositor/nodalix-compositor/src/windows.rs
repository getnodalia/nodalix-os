// SPDX-License-Identifier: GPL-3.0-or-later
//! What can be done to a window: place it, focus it, snap it, make it full screen, close it.

use std::cell::RefCell;

use std::time::Instant;

use nodalia_theme::motion;
use smithay::{
    desktop::{Window, layer_map_for_output},
    output::Output,
    reexports::{
        wayland_protocols::xdg::shell::server::xdg_toplevel::State as Toplevel,
        wayland_server::protocol::wl_surface::WlSurface,
    },
    utils::{Logical, Point, Rectangle, SERIAL_COUNTER},
    wayland::{foreign_toplevel_list::ForeignToplevelHandle, seat::WaylandFocus},
};

use crate::{
    State,
    geometry::{self, Area, Snap},
    ghost::Morph,
    grabs::Resize,
};

pub const TILED: [Toplevel; 4] = [
    Toplevel::TiledLeft,
    Toplevel::TiledRight,
    Toplevel::TiledTop,
    Toplevel::TiledBottom,
];

/// What the engine remembers about each window.
#[derive(Default)]
pub struct Memory {
    pub snap: Option<Snap>,
    pub fullscreen: bool,
    pub installer: bool,
    /// Where the window was before it was snapped or made full screen.
    pub floating: Option<Rectangle<i32, Logical>>,
    pub resize: Option<Resize>,
    pub listed: Option<ForeignToplevelHandle>,
    /// When it first showed, while that is recent enough to animate.
    pub appeared: Option<Instant>,
    /// A number of its own, in the order windows showed.
    pub id: u64,
    /// The mosaic has placed it.
    pub tiled: bool,
    /// Stable desktop identity while minimised, even if other desktops disappear.
    pub minimized_on: Option<u64>,
    /// Kept out of the mosaic by choice or the overflow policy.
    pub loose: bool,
    /// It is being drawn on its way to a new size or place.
    pub morph: Option<Morph>,
}

pub fn memory<T>(window: &Window, use_it: impl FnOnce(&mut Memory) -> T) -> T {
    window
        .user_data()
        .insert_if_missing(RefCell::<Memory>::default);
    let cell = window
        .user_data()
        .get::<RefCell<Memory>>()
        .expect("inserted above");
    use_it(&mut cell.borrow_mut())
}

pub fn rectangle(area: Area) -> Rectangle<i32, Logical> {
    Rectangle::new((area.x, area.y).into(), (area.width, area.height).into())
}

pub fn installer(window: &Window) -> bool {
    memory(window, |m| m.installer)
}

impl State {
    pub fn setup_active(&self) -> bool {
        self.pending.iter().any(installer) || self.space.elements().any(installer)
    }

    pub fn window_for(&self, surface: &WlSurface) -> Option<Window> {
        self.space
            .elements()
            .chain(self.pending.iter())
            .chain(self.minimized.iter().map(|(window, _)| window))
            .chain(self.workspaces.parked().map(|(window, _)| window))
            .find(|window| window.wl_surface().is_some_and(|own| *own == *surface))
            .cloned()
    }

    /// The window the keyboard is writing to.
    pub fn focused_window(&self) -> Option<Window> {
        let surface = self.seat.get_keyboard()?.current_focus()?;
        self.window_for(&surface)
    }

    /// The screen a window is mostly on.
    pub fn output_of(&self, window: &Window) -> Option<Output> {
        let mut outputs = self.space.outputs();
        let first = outputs.next()?;
        if outputs.next().is_none() {
            return Some(first.clone());
        }
        if let Some(output) = self.landing_output(window) {
            return Some(output);
        }
        let visible = self.space.element_geometry(window).and_then(|area| {
            crate::screens::owner(
                area,
                self.space
                    .outputs()
                    .filter_map(|output| Some((output, self.space.output_geometry(output)?))),
            )
        });
        Some(visible.unwrap_or(first).clone())
    }

    /// The screen the pointer is on.
    pub fn pointer_output(&self) -> Option<Output> {
        let at = self.seat.get_pointer()?.current_location();
        self.space.output_under(at).next().cloned()
    }

    /// Where a window is, or where it will be back on its workspace.
    pub fn place_of(&self, window: &Window) -> Point<i32, Logical> {
        self.space.element_location(window).unwrap_or_else(|| {
            (0..self.workspaces.count())
                .flat_map(|index| self.workspaces.get(index))
                .find(|(parked, _)| parked == window)
                .map_or_else(Point::default, |(_, at)| *at)
        })
    }

    /// The part of a screen that bars and docks leave free.
    pub fn usable_area(&self, output: &Output) -> Area {
        let origin = self
            .space
            .output_geometry(output)
            .map_or_else(Point::default, |g| g.loc);
        let free = layer_map_for_output(output).non_exclusive_zone();
        Area {
            x: origin.x + free.loc.x,
            y: origin.y + free.loc.y,
            width: free.size.w,
            height: free.size.h,
        }
    }

    /// Places a window that has just drawn for the first time, and gives it the keyboard.
    pub fn show(&mut self, window: &Window) {
        let Some(output) = self
            .pointer_output()
            .or_else(|| {
                self.focused_window()
                    .and_then(|focused| self.output_of(&focused))
            })
            .or_else(|| self.space.outputs().next().cloned())
        else {
            return;
        };
        self.close_overview();
        let size = window.geometry().size;
        let at = geometry::placement(self.usable_area(&output), size.w, size.h, self.opened);
        self.opened += 1;
        let appeared = self.animations.begin(motion::ENTER);
        let id = self.opened as u64;
        memory(window, |m| {
            if !m.installer {
                m.appeared = appeared;
            }
            m.id = id;
        });
        self.make_room(window, &output);
        self.space.map_element(window.clone(), at, true);
        self.refresh_window_scale(window);
        // A window may ask to be maximised or full screen before it first draws.
        let (snap, fullscreen) = memory(window, |m| (m.snap, m.fullscreen));
        if fullscreen {
            self.set_fullscreen(window, true);
        } else if let Some(snap) = snap {
            self.snap(window, snap);
        }
        self.focus(Some(window));
    }

    pub fn minimize(&mut self, window: &Window) {
        if installer(window) {
            return;
        }
        if self.lock.locked || self.carried.as_ref() == Some(window) {
            return;
        }
        let Some(at) = self.space.element_location(window) else {
            return;
        };
        let focused = self.focused_window().as_ref() == Some(window);
        self.forget_overview_mark(window);
        self.fold_ghost(window);
        memory(window, |m| m.morph = None);
        window.set_activated(false);
        if let Some(toplevel) = window.toplevel() {
            toplevel.send_pending_configure();
        }
        self.space.unmap_elem(window);
        memory(window, |m| m.minimized_on = Some(self.workspaces.key()));
        self.minimized.push((window.clone(), at));
        if focused {
            self.focus_topmost();
        }
        self.queue_redraw();
    }

    pub fn focus(&mut self, window: Option<&Window>) {
        // Behind the lock nothing takes the keyboard.
        if self.lock.locked {
            return;
        }
        // Restore into the current workspace, including after a monitor went away.
        if let Some(window) = window
            && let Some(slot) = self.minimized.iter().position(|(w, _)| w == window)
        {
            let (_, mut at) = self.minimized.remove(slot);
            memory(window, |m| m.minimized_on = None);
            let size = window.geometry().size;
            let bounds = Rectangle::new(at, size);
            if !self.space.outputs().any(|output| {
                self.space
                    .output_geometry(output)
                    .is_some_and(|screen| screen.overlaps(bounds))
            }) && let Some(output) = self.space.outputs().next()
            {
                at = geometry::placement(self.usable_area(output), size.w, size.h, 0).into();
            }
            self.space.map_element(window.clone(), at, false);
            let (snap, fullscreen) = memory(window, |m| (m.snap, m.fullscreen));
            if fullscreen {
                self.set_fullscreen(window, true);
            } else if let Some(snap) = snap {
                self.snap(window, snap);
            }
            self.refresh_window_scale(window);
            self.unfold(window);
        }
        // Focusing a window on another workspace goes there first.
        if let Some(window) = window
            && let Some(index) = self.workspaces.index_of(|(parked, _)| parked == window)
        {
            self.switch_workspace(index);
        }
        // A window that appears or is picked puts the application view away; with no window
        // to go to, the keyboard stays with the view.
        if self.launcher_open() {
            if window.is_none() {
                return;
            }
            self.close_launcher();
        }
        if let Some(window) = window {
            self.close_cards();
            self.used(window);
            self.space.raise_element(window, true);
        } else {
            for window in self.space.elements() {
                window.set_activated(false);
            }
        }
        for window in self.space.elements() {
            if let Some(toplevel) = window.toplevel() {
                toplevel.send_pending_configure();
            }
        }
        let surface = window.and_then(|w| w.wl_surface().map(std::borrow::Cow::into_owned));
        if let Some(keyboard) = self.seat.get_keyboard() {
            keyboard.set_focus(self, surface, SERIAL_COUNTER.next_serial());
        }
        self.queue_redraw();
    }

    /// Gives the keyboard to the window on top, after another one has gone.
    pub fn focus_topmost(&mut self) {
        let top = self.space.elements().next_back().cloned();
        self.focus(top.as_ref());
    }

    pub fn close(&self, window: &Window) {
        if installer(window) {
            return;
        }
        if let Some(toplevel) = window.toplevel() {
            toplevel.send_close();
        }
    }

    fn remember_floating(&self, window: &Window) {
        let now = self
            .space
            .element_location(window)
            .map(|at| Rectangle::new(at, window.geometry().size));
        memory(window, |m| {
            // In the mosaic what it was before is already kept.
            if std::mem::take(&mut m.tiled) {
                return;
            }
            if m.snap.is_none() && !m.fullscreen {
                m.floating = now;
            }
        });
    }

    fn configure(
        &mut self,
        window: &Window,
        to: Rectangle<i32, Logical>,
        snap: Option<Snap>,
        fullscreen: bool,
    ) {
        let Some(toplevel) = window.toplevel() else {
            return;
        };
        toplevel.with_pending_state(|state| {
            state.size = Some(to.size);
            for tiled in TILED {
                state.states.unset(tiled);
            }
            state.states.unset(Toplevel::Maximized);
            state.states.unset(Toplevel::Fullscreen);
            match snap {
                _ if fullscreen => {
                    state.states.set(Toplevel::Fullscreen);
                }
                Some(Snap::Maximized) => {
                    state.states.set(Toplevel::Maximized);
                }
                Some(_) => {
                    for tiled in TILED {
                        state.states.set(tiled);
                    }
                }
                None => {}
            }
        });
        if toplevel.is_initial_configure_sent() {
            toplevel.send_pending_configure();
        }
        if !installer(window) {
            self.start_morph(window, to);
        }
        if self.space.element_location(window).is_some() {
            self.space.map_element(window.clone(), to.loc, false);
            self.refresh_window_scale(window);
        }
        self.queue_redraw();
    }

    pub fn snap(&mut self, window: &Window, snap: Snap) {
        let Some(output) = self.output_of(window) else {
            return;
        };
        self.snap_on(window, snap, &output);
    }

    /// Move to another output without dropping a snap or losing the floating restore point.
    pub fn move_to_output(&mut self, window: &Window, output: &Output) {
        if self.space.element_location(window).is_none()
            || self.output_of(window).as_ref() == Some(output)
        {
            return;
        }
        let usable = self.usable_area(output);
        let centred = |mut rect: Rectangle<i32, Logical>| {
            rect.size.w = rect.size.w.min(usable.width.max(1));
            rect.size.h = rect.size.h.min(usable.height.max(1));
            rect.loc = geometry::placement(usable, rect.size.w, rect.size.h, 0).into();
            rect
        };
        let (snap, fullscreen) = memory(window, |m| {
            m.floating = m.floating.map(centred);
            (m.snap, m.fullscreen)
        });
        let to = if fullscreen {
            let Some(screen) = self.space.output_geometry(output) else {
                return;
            };
            screen
        } else if let Some(snap) = snap {
            rectangle(geometry::snapped(usable, snap))
        } else {
            centred(window.geometry())
        };
        self.configure(window, to, snap, fullscreen);
    }

    /// The pointer can be over a different screen while most of the window remains behind.
    pub fn snap_on(&mut self, window: &Window, snap: Snap, output: &Output) {
        if installer(window) {
            return;
        }
        self.remember_floating(window);
        memory(window, |m| {
            m.snap = Some(snap);
            m.fullscreen = false;
        });
        let to = rectangle(geometry::snapped(self.usable_area(output), snap));
        self.configure(window, to, Some(snap), false);
    }

    pub fn set_fullscreen(&mut self, window: &Window, fullscreen: bool) {
        let Some(output) = self.output_of(window) else {
            return;
        };
        if fullscreen || installer(window) {
            let Some(screen) = self.space.output_geometry(&output) else {
                return;
            };
            self.remember_floating(window);
            memory(window, |m| m.fullscreen = true);
            self.configure(window, screen, None, true);
            return;
        }
        if !memory(window, |m| std::mem::take(&mut m.fullscreen)) {
            return;
        }
        match memory(window, |m| m.snap) {
            Some(snap) => self.snap(window, snap),
            None => self.restore(window),
        }
    }

    /// Back to the size and place the window had before.
    pub fn restore(&mut self, window: &Window) {
        if installer(window) {
            return;
        }
        let floating = memory(window, |m| {
            m.snap = None;
            m.fullscreen = false;
            m.floating.take()
        });
        let at = self.space.element_location(window).unwrap_or_default();
        let to = floating.unwrap_or_else(|| Rectangle::new(at, window.geometry().size));
        self.configure(window, to, None, false);
    }

    /// The full screen window on top of a screen, which hides the bar. While the application
    /// view is open nothing does.
    pub fn fullscreen_on(&self, output: &Output) -> Option<Window> {
        if self.launcher_open() {
            return None;
        }
        self.space
            .elements()
            .rev()
            .find(|window| self.output_of(window).as_ref() == Some(output))
            .filter(|window| memory(window, |m| m.fullscreen))
            .cloned()
    }
}
