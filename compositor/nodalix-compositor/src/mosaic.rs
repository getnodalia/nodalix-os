// SPDX-License-Identifier: GPL-3.0-or-later
//! Windows that share the screen: the automatic mosaic, and dropping a dragged window at an
//! edge or a layout in the top strip.

mod guide;
mod plan;
pub(crate) mod protocol;
mod transfer;
pub use guide::Preview;
use guide::{Limits, Picker};
use plan::Group;
pub(crate) use transfer::Landing;

use std::collections::HashMap;

use nodalia_theme::motion;
use smithay::{
    desktop::Window,
    output::Output,
    reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State as Toplevel,
    utils::{Logical, Point, Rectangle},
    wayland::{compositor, shell::xdg::SurfaceCachedState},
};

use crate::{
    State,
    geometry::{self, Area, GAP, Snap},
    tiling::{self, Pulled, Side, Sizes, Tree},
    windows::{TILED, memory, rectangle},
};

/// Work per output is bounded even when many applications start at once.
const MOST: usize = tiling::MAX_TILES;

#[derive(Debug, Default)]
pub struct Mosaic {
    pub on: bool,
    pub picker: Picker,
    listeners: protocol::Listeners,
    /// One tree for each workspace on each screen.
    groups: HashMap<(u64, String), Group>,
    /// Reuse storage between dispatches without holding on to any clients.
    screens: Vec<Screen<Output, Window>>,
}

#[derive(Debug)]
struct Screen<O, W> {
    output: O,
    key: (u64, String),
    windows: Vec<W>,
}

/// Classify every client before moving any of them. A multi-monitor setup
/// needs one geometry query per window, and a single screen needs none.
fn distribute<'a, O: Eq, W: Clone + 'a>(
    screens: &mut [Screen<O, W>],
    windows: impl Iterator<Item = &'a W>,
    owner: impl Fn(&W) -> Option<O>,
) {
    match screens {
        [] => (),
        [only] => only.windows.extend(windows.cloned()),
        many => {
            for window in windows {
                if let Some(output) = owner(window)
                    && let Some(screen) = many.iter_mut().find(|s| s.output == output)
                {
                    screen.windows.push(window.clone());
                }
            }
        }
    }
}

fn id(window: &Window) -> tiling::Id {
    memory(window, |m| m.id)
}

fn inside(usable: Area) -> Area {
    Area {
        x: usable.x + GAP,
        y: usable.y + GAP,
        width: (usable.width - GAP * 2).max(1),
        height: (usable.height - GAP * 2).max(1),
    }
}

/// Per-axis bounds. Wayland uses zero for an unconstrained dimension.
fn limits(window: &Window) -> Limits {
    let Some(toplevel) = window.toplevel() else {
        return Limits::default();
    };
    compositor::with_states(toplevel.wl_surface(), |states| {
        let mut cached = states.cached_state.get::<SurfaceCachedState>();
        let (least, most) = (cached.current().min_size, cached.current().max_size);
        Limits {
            min: (least.w, least.h),
            max: (most.w, most.h),
        }
    })
}

impl State {
    /// Avoid interpreting a size assigned by the mosaic as a new preferred
    /// size. Otherwise repeated reflows could shrink controls indefinitely.
    fn candidate(window: &Window, area: Area) -> Option<(tiling::Id, plan::Space)> {
        if window.toplevel()?.parent().is_some() {
            return None;
        }
        let (id, original) = memory(window, |m| {
            (!m.installer && !m.fullscreen && m.snap.is_none() && !m.loose).then(|| {
                let initial = m
                    .floating
                    .filter(|_| m.tiled)
                    .map_or_else(|| window.geometry().size, |r| r.size);
                (m.id, (initial.w, initial.h))
            })
        })?;
        Some((id, plan::space(limits(window), original, area)?))
    }

    fn sizes(&self, area: Area) -> Sizes {
        self.space
            .elements()
            .filter_map(|w| Self::candidate(w, area))
            .map(|(id, request)| (id, request.compact))
            .collect()
    }

    /// Only a new, sizeable toplevel can open a fresh desktop. Reflows,
    /// title changes, dialogs and hotplug never move an existing session.
    pub fn make_room(&mut self, window: &Window, output: &Output) {
        if !self.mosaic.on
            || self.lock.locked
            || self.setup_active()
            || self.carried.is_some()
            || self.switcher_open()
        {
            return;
        }
        let area = inside(self.usable_area(output));
        let Some(incoming) = Self::candidate(window, area) else {
            return;
        };
        let mut current = self
            .space
            .elements()
            .filter(|w| self.output_of(w).as_ref() == Some(output))
            .filter_map(|w| Self::candidate(w, area))
            .peekable();
        if current.peek().is_none() {
            return;
        }
        let key = (self.workspaces.key(), output.name());
        let group = self.mosaic.groups.get(&key);
        let used = self.focused_window().map(|w| id(&w));
        if let Some(prepared) = group
            .unwrap_or(&Group::default())
            .prepare(area, current, incoming, used)
        {
            self.mosaic.groups.insert(key, prepared);
            return;
        }
        if !self.multitasking.prefs.overflow_workspace {
            // Keep the existing layout intact. The usual floating shortcut can
            // still put this window back in the mosaic when there is room.
            memory(window, |m| m.loose = true);
            return;
        }
        // A burst of first commits may precede the event loop's normal tidy.
        // Leave occupied desktops intact, including those on other outputs.
        self.tidy_workspaces();
        let fresh = self.workspaces.count() - 1;
        if fresh != self.workspaces.active() && self.workspaces.get(fresh).is_empty() {
            self.switch_workspace(fresh);
            self.indicate_workspace(true);
        }
    }

    /// Gives every window of the workspace its place in the mosaic.
    pub fn retile(&mut self) {
        // A window being carried keeps its place until it is let go.
        if !self.mosaic.on || self.carried.is_some() || self.lock.locked || self.setup_active() {
            return;
        }
        let mut screens = std::mem::take(&mut self.mosaic.screens);
        let desktop = self.workspaces.key();
        if !screens.iter().map(|s| &s.output).eq(self.space.outputs()) {
            screens.clear();
            screens.extend(self.space.outputs().map(|o| Screen {
                output: o.clone(),
                key: (desktop, o.name()),
                windows: Vec::new(),
            }));
        }
        self.mosaic.groups.retain(|(key, name), _| {
            self.workspaces.index_for_key(*key).is_some()
                && screens.iter().any(|s| s.key.1 == *name)
        });
        distribute(&mut screens, self.space.elements(), |w| self.output_of(w));
        let used = self.focused_window().map(|window| id(&window));
        let mut moved = false;
        for screen in &mut screens {
            screen.key.0 = desktop;
            moved |= self.retile_screen(screen, used);
            screen.windows.clear();
        }
        self.mosaic.screens = screens;
        if moved {
            // Moving a window brings it up; the floating ones go back over the mosaic.
            let loose: Vec<Window> = self
                .space
                .elements()
                .filter(|window| !memory(window, |m| m.tiled))
                .cloned()
                .collect();
            for window in loose {
                self.space.raise_element(&window, false);
            }
        }
    }

    fn retile_screen(&mut self, screen: &Screen<Output, Window>, used: Option<tiling::Id>) -> bool {
        let area = inside(self.usable_area(&screen.output));
        let on_screen = &screen.windows;
        let (key, mut group) = self
            .mosaic
            .groups
            .remove_entry(&screen.key)
            .unwrap_or_else(|| (screen.key.clone(), Group::default()));
        let updated = group.fit(
            area,
            on_screen.iter().filter_map(|w| Self::candidate(w, area)),
            used,
        );
        let mut moved = false;
        for window in on_screen {
            let own = id(window);
            if let Some((_, place)) = group.places.iter().find(|(placed, _)| *placed == own) {
                let to = rectangle(*place);
                if updated
                    || !memory(window, |m| m.tiled)
                    || self.space.element_location(window) != Some(to.loc)
                {
                    moved |= self.put_in_mosaic(window, to);
                }
            } else {
                moved |= self.untile(window);
            }
        }
        self.mosaic.groups.insert(key, group);
        moved
    }

    fn put_in_mosaic(&mut self, window: &Window, to: Rectangle<i32, Logical>) -> bool {
        let Some(toplevel) = window.toplevel() else {
            return false;
        };
        let (size, tiled) = toplevel
            .with_pending_state(|state| (state.size, state.states.contains(Toplevel::TiledLeft)));
        let at = self.space.element_location(window);
        if tiled && size == Some(to.size) && at == Some(to.loc) {
            return false;
        }
        // What it was before, to give it back if it leaves.
        let before = Rectangle::new(
            at.unwrap_or_default(),
            size.unwrap_or_else(|| window.geometry().size),
        );
        memory(window, |m| {
            if !m.tiled {
                m.tiled = true;
                m.floating = Some(before);
            }
        });
        toplevel.with_pending_state(|state| {
            state.size = Some(to.size);
            state.states.unset(Toplevel::Maximized);
            state.states.unset(Toplevel::Fullscreen);
            for edge in TILED {
                state.states.set(edge);
            }
        });
        if toplevel.is_initial_configure_sent() {
            toplevel.send_pending_configure();
        }
        self.start_morph(window, to);
        self.queue_redraw();
        if at == Some(to.loc) {
            return false;
        }
        self.space.map_element(window.clone(), to.loc, false);
        true
    }

    /// Leaving the layout should return a window to its floating rectangle,
    /// including when a previously viable split no longer fits.
    fn untile(&mut self, window: &Window) -> bool {
        let restore = memory(window, |m| {
            std::mem::take(&mut m.tiled) && !m.fullscreen && m.snap.is_none()
        });
        if restore {
            self.restore(window);
        }
        restore
    }

    pub fn toggle_mosaic(&mut self) {
        if self.carried.is_none() {
            self.set_mosaic(!self.mosaic.on);
        }
    }

    fn set_mosaic(&mut self, enabled: bool) {
        self.multitasking.save(enabled);
        self.apply_mosaic(enabled);
    }

    pub(crate) fn apply_mosaic(&mut self, enabled: bool) {
        if enabled == self.mosaic.on {
            return;
        }
        self.mosaic.on = enabled;
        self.mosaic.listeners.changed(enabled);
        self.mosaic.groups.clear();
        if !enabled {
            self.mosaic.screens.clear();
            // Parked and minimised clients have no position in Space. Update
            // their stored position before restore consumes the saved rectangle.
            for (window, at) in self.workspaces.parked_mut().chain(&mut self.minimized) {
                if let Some(saved) = memory(window, |m| {
                    m.floating
                        .filter(|_| m.tiled && !m.fullscreen && m.snap.is_none())
                }) {
                    *at = saved.loc;
                }
            }
            let order: Vec<_> = self.space.elements().cloned().collect();
            for window in self.open_windows().cloned().collect::<Vec<_>>() {
                self.untile(&window);
            }
            for window in order {
                self.space.raise_element(&window, false);
            }
        }
        tracing::info!(on = self.mosaic.on, "automatic tiling");
        self.queue_redraw();
    }

    /// Reuse the same directional rule as monitor navigation. No wrapping
    /// into a different output or selecting a tile across a diagonal.
    pub fn mosaic_neighbour(
        &mut self,
        window: &Window,
        direction: crate::overview::Direction,
        swap: bool,
    ) {
        if self.carried.is_some() || !self.in_mosaic(window) {
            return;
        }
        let Some(output) = self.output_of(window) else {
            return;
        };
        let key = (self.workspaces.key(), output.name());
        let Some(group) = self.mosaic.groups.get_mut(&key) else {
            return;
        };
        let Some(from) = group.places.iter().position(|(own, _)| *own == id(window)) else {
            return;
        };
        let places: Vec<_> = group
            .places
            .iter()
            .map(|(_, p)| rectangle(*p).to_f64())
            .collect();
        let Some(next) = crate::overview::adjacent_screen(&places, from, direction) else {
            return;
        };
        let target = group.places[next].0;
        if swap {
            if group.swap(id(window), target) {
                self.queue_redraw();
            }
        } else {
            let other = self
                .space
                .elements()
                .find(|other| id(other) == target)
                .cloned();
            if let Some(other) = other {
                self.focus(Some(&other));
            }
        }
    }

    /// Takes one window out of the mosaic, back to its own size, or puts it in again.
    pub fn toggle_loose(&mut self, window: &Window) {
        let loose = memory(window, |m| {
            m.loose = !m.loose;
            m.loose
        });
        if loose && self.mosaic.on && memory(window, |m| m.tiled) {
            self.untile(window);
            self.space.raise_element(window, true);
        }
        self.queue_redraw();
    }

    /// The tree a screen would have with `window` dropped at `at`, and its place there.
    fn dropped(&self, window: &Window, at: Point<f64, Logical>) -> Option<(Output, Tree, Area)> {
        let output = self.space.output_under(at).next()?.clone();
        let usable = self.usable_area(&output);
        let area = inside(usable);
        let own = id(window);
        let key = (self.workspaces.key(), output.name());
        let mut tree = self
            .mosaic
            .groups
            .get(&key)
            .map(|g| g.tree.clone())
            .unwrap_or_default();
        Self::candidate(window, area)?;
        let sizes = self.sizes(area);
        let places = tree.lay(area, GAP, &sizes);
        // The bar and the gap around count as the edge next to them.
        let point = (
            (at.x as i32).clamp(area.x, area.x + area.width - 1),
            (at.y as i32).clamp(area.y, area.y + area.height - 1),
        );
        match tiling::drop_target(&places, area, point, own) {
            Some(drop) if tree.ids().contains(&own) => tree.move_to(own, drop),
            Some(drop) => {
                let side = match drop.side {
                    Side::Center => Side::Right,
                    side => side,
                };
                tree.insert(own, drop.target, side);
            }
            None if tree.ids().is_empty() => tree.insert(own, None, Side::Right),
            None => return None,
        }
        if tree.ids().len() > MOST || !tree.fits(area, GAP, &sizes) {
            return None;
        }
        let place = tree
            .lay(area, GAP, &sizes)
            .into_iter()
            .find(|(placed, _)| *placed == own)?
            .1;
        Some((output, tree, place))
    }

    pub fn snap_fits(&self, window: &Window, snap: Snap, output: &Output) -> bool {
        window.toplevel().is_some()
            && limits(window).fits(geometry::snapped(self.usable_area(output), snap))
    }

    /// The release samples the same picker as motion, including client size
    /// changes and the actual output under the pointer.
    fn manual_target(
        &mut self,
        window: &Window,
        at: Point<f64, Logical>,
    ) -> Option<(Output, Snap)> {
        let Some(output) = self.space.output_under(at).next().cloned() else {
            self.mosaic.picker.guide = None;
            return None;
        };
        let screen = self.space.output_geometry(&output)?;
        let screen = Area {
            x: screen.loc.x,
            y: screen.loc.y,
            width: screen.size.w,
            height: screen.size.h,
        };
        let usable = self.usable_area(&output);
        let snap = self.mosaic.picker.target(
            screen,
            usable,
            (at.x.floor() as i32, at.y.floor() as i32),
            || limits(window),
            || self.animations.begin(motion::ENTER),
        )?;
        Some((output, snap))
    }

    /// Let Esc dismiss the guide without cancelling the move or sending that
    /// keystroke to the client. A release on the edge must not snap afterwards.
    pub fn dismiss_snap(&mut self) -> bool {
        let Some(window) = self.carried.as_ref() else {
            return false;
        };
        if self.in_mosaic(window) || (self.mosaic.picker.guide.is_none() && self.preview.is_none())
        {
            return false;
        }
        self.mosaic.picker.cancel();
        self.preview = None;
        self.queue_redraw();
        true
    }

    fn in_mosaic(&self, window: &Window) -> bool {
        self.mosaic.on && memory(window, |m| m.tiled)
    }

    /// Shows where the carried window would go if let go now.
    pub fn preview_drop(&mut self, window: &Window, at: Point<f64, Logical>) {
        let area = if self.in_mosaic(window) {
            self.mosaic.picker.guide = None;
            self.dropped(window, at).map(|(_, _, place)| place)
        } else {
            self.manual_target(window, at)
                .map(|(output, snap)| geometry::snapped(self.usable_area(&output), snap))
        };
        if area.is_none() && self.mosaic.picker.guide.is_none() {
            self.preview = None;
        } else {
            Preview::follow(&mut self.preview, area.map(rectangle), || {
                self.animations.begin(motion::STATE)
            });
        }
        self.queue_redraw();
    }

    /// Lets the carried window go. `from` is where it was when it was picked up.
    pub fn drop_window(
        &mut self,
        window: &Window,
        at: Point<f64, Logical>,
        from: Rectangle<i32, Logical>,
    ) {
        self.preview = None;
        if self.in_mosaic(window) {
            let Some((output, tree, _)) = self.dropped(window, at) else {
                return;
            };
            let workspace = self.workspaces.key();
            let own = id(window);
            for ((key, _), group) in &mut self.mosaic.groups {
                if *key == workspace {
                    group.tree.remove(own);
                    group.area = None;
                }
            }
            // It may come from another screen.
            let size = window.geometry().size;
            let screen = self.space.output_geometry(&output);
            if let Some(screen) = screen
                && self.output_of(window).as_ref() != Some(&output)
            {
                let middle = screen.loc + screen.size.to_point().downscale(2);
                self.space
                    .map_element(window.clone(), middle - size.to_point().downscale(2), true);
            }
            self.mosaic
                .groups
                .insert((workspace, output.name()), Group::from_tree(tree));
        } else if let Some((output, snap)) = self.manual_target(window, at) {
            self.snap_on(window, snap, &output);
            // Restoring it goes back to where it was picked up.
            memory(window, |m| m.floating = Some(from));
        }
    }

    /// Follows the pulled edges of a window in the mosaic.
    pub fn resize_in_mosaic(&mut self, window: &Window, pulled: Pulled, frame: Area) {
        let Some(output) = self.output_of(window) else {
            return;
        };
        let area = inside(self.usable_area(&output));
        let sizes = self.sizes(area);
        let key = (self.workspaces.key(), output.name());
        if let Some(group) = self.mosaic.groups.get_mut(&key) {
            group.area = None;
            group
                .tree
                .resize(id(window), pulled, frame, area, GAP, &sizes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn one_owner_lookup_per_client_across_screens_and_none_on_one_display() {
        let mut screens = [0, 1, 2].map(|output| Screen {
            output,
            key: (0, output.to_string()),
            windows: Vec::new(),
        });
        let windows = [4, 3, 5, 6, 8, 1];
        let calls = Cell::new(0);
        distribute(&mut screens, windows.iter(), |w| {
            calls.set(calls.get() + 1);
            Some(w % 3)
        });
        assert_eq!(calls.get(), windows.len());
        assert_eq!(screens[0].windows, [3, 6]);
        assert_eq!(screens[1].windows, [4, 1]);
        assert_eq!(screens[2].windows, [5, 8]);
        screens[0].windows.clear();
        distribute(&mut screens[..1], windows.iter(), |_| {
            panic!("unexpected lookup")
        });
        assert_eq!(screens[0].windows, windows);
    }
}
