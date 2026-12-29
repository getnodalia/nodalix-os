// SPDX-License-Identifier: GPL-3.0-or-later
//! Windows that share the screen: the automatic mosaic, and dropping a dragged window at an
//! edge to take half or a quarter of it.

use std::{collections::HashMap, process::Command, time::Instant};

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

/// The most windows the mosaic shares one screen between; more of them float.
const MOST: usize = 4;

#[derive(Debug, Default)]
pub struct Mosaic {
    pub on: bool,
    /// One tree for each workspace on each screen.
    groups: HashMap<(u64, String), Tree>,
}

impl Mosaic {
    /// On if the desktop has Nodalix's automatic tiling on, or `NODALIX_TILING` says so.
    pub fn new() -> Self {
        let on = match std::env::var("NODALIX_TILING") {
            Ok(value) => value == "1",
            Err(_) => Command::new("dconf")
                .args(["read", "/com/nodalix/shell/extensions/autotiling/enabled"])
                .output()
                .is_ok_and(|answer| answer.stdout.starts_with(b"true")),
        };
        Mosaic {
            on,
            groups: HashMap::new(),
        }
    }
}

/// Where a window being dragged would go when let go.
#[derive(Debug)]
pub struct Preview {
    pub window: Window,
    pub hint: crate::anim::Hint,
    pub since: Option<Instant>,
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

/// The size a program says its window cannot go below, and whether it cannot change at all.
fn limits(window: &Window) -> ((i32, i32), bool) {
    let Some(toplevel) = window.toplevel() else {
        return ((0, 0), true);
    };
    compositor::with_states(toplevel.wl_surface(), |states| {
        let mut cached = states.cached_state.get::<SurfaceCachedState>();
        let (least, most) = (cached.current().min_size, cached.current().max_size);
        let fixed = least.w > 0 && least.h > 0 && least == most;
        ((least.w, least.h), fixed)
    })
}

impl State {
    /// Whether the mosaic may give this window a place.
    fn tileable(window: &Window) -> bool {
        let Some(toplevel) = window.toplevel() else {
            return false;
        };
        // Dialogs and windows of one size stay where they are.
        toplevel.parent().is_none()
            && !limits(window).1
            && memory(window, |m| !m.fullscreen && m.snap.is_none() && !m.loose)
    }

    fn sizes<'a>(windows: impl Iterator<Item = &'a Window>) -> Sizes {
        windows
            .map(|window| (id(window), limits(window).0))
            .collect()
    }

    /// Gives every window of the workspace its place in the mosaic.
    pub fn retile(&mut self) {
        // A window being carried keeps its place until it is let go.
        if !self.mosaic.on || self.carried.is_some() {
            return;
        }
        let mut moved = false;
        for output in self.space.outputs().cloned().collect::<Vec<_>>() {
            moved |= self.retile_screen(&output);
        }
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

    fn retile_screen(&mut self, output: &Output) -> bool {
        let area = inside(self.usable_area(output));
        let on_screen: Vec<Window> = self
            .space
            .elements()
            .filter(|window| self.output_of(window).as_ref() == Some(output))
            .cloned()
            .collect();
        let mut windows: Vec<Window> = on_screen
            .iter()
            .filter(|window| Self::tileable(window))
            .cloned()
            .collect();
        windows.sort_by_key(id);
        let sizes = Self::sizes(windows.iter());
        let used = self.focused_window().map(|window| id(&window));
        let key = (self.workspaces.key(), output.name());
        let mut tree = self.mosaic.groups.remove(&key).unwrap_or_default();
        for gone in tree.ids() {
            if !windows.iter().any(|window| id(window) == gone) {
                tree.remove(gone);
            }
        }
        // A screen that shrank has to let some go.
        while tree.ids().len() > 1 && !tree.fits(area, GAP, &sizes) {
            if let Some(&last) = tree.ids().last() {
                tree.remove(last);
            }
        }
        for window in &windows {
            let own = id(window);
            if tree.ids().len() < MOST && !tree.ids().contains(&own) {
                tree.add(own, area, GAP, &sizes, used);
            }
        }
        let places = tree.lay(area, GAP, &sizes);
        self.mosaic.groups.insert(key, tree);

        let mut moved = false;
        for window in on_screen {
            let own = id(&window);
            match places.iter().find(|(placed, _)| *placed == own) {
                Some((_, place)) => moved |= self.put_in_mosaic(&window, rectangle(*place)),
                None => self.untile(&window),
            }
        }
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

    /// Lets a window out of the mosaic where it is.
    fn untile(&mut self, window: &Window) {
        if !memory(window, |m| std::mem::take(&mut m.tiled)) || memory(window, |m| m.fullscreen) {
            return;
        }
        let Some(toplevel) = window.toplevel() else {
            return;
        };
        if memory(window, |m| m.snap.is_some()) {
            return;
        }
        toplevel.with_pending_state(|state| {
            for edge in TILED {
                state.states.unset(edge);
            }
        });
        if toplevel.is_initial_configure_sent() {
            toplevel.send_pending_configure();
        }
    }

    pub fn toggle_mosaic(&mut self) {
        self.mosaic.on = !self.mosaic.on;
        self.mosaic.groups.clear();
        if !self.mosaic.on {
            for window in self.open_windows().cloned().collect::<Vec<_>>() {
                self.untile(&window);
            }
        }
        tracing::info!(on = self.mosaic.on, "automatic tiling");
        self.queue_redraw();
    }

    /// Takes one window out of the mosaic, back to its own size, or puts it in again.
    pub fn toggle_loose(&mut self, window: &Window) {
        let loose = memory(window, |m| {
            m.loose = !m.loose;
            m.loose
        });
        if loose && self.mosaic.on && memory(window, |m| m.tiled) {
            self.untile(window);
            self.restore(window);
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
        let mut tree = self.mosaic.groups.get(&key).cloned().unwrap_or_default();
        let mut sizes = Self::sizes(self.space.elements());
        sizes.insert(own, limits(window).0);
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
        if !tree.fits(area, GAP, &sizes) {
            return None;
        }
        let place = tree
            .lay(area, GAP, &sizes)
            .into_iter()
            .find(|(placed, _)| *placed == own)?
            .1;
        Some((output, tree, place))
    }

    /// The half, quarter or whole of the screen that a floating window dragged to `at` would
    /// take.
    fn edge_at(&self, at: Point<f64, Logical>) -> Option<(Output, Snap)> {
        let output = self.space.output_under(at).next()?.clone();
        let screen = self.space.output_geometry(&output)?;
        let screen = Area {
            x: screen.loc.x,
            y: screen.loc.y,
            width: screen.size.w,
            height: screen.size.h,
        };
        let snap = geometry::edge(
            screen,
            self.usable_area(&output),
            (at.x as i32, at.y as i32),
        )?;
        Some((output, snap))
    }

    fn in_mosaic(&self, window: &Window) -> bool {
        self.mosaic.on && memory(window, |m| m.tiled)
    }

    /// Shows where the carried window would go if let go now.
    pub fn preview_drop(&mut self, window: &Window, at: Point<f64, Logical>) {
        let area = if self.in_mosaic(window) {
            self.dropped(window, at).map(|(_, _, place)| place)
        } else {
            self.edge_at(at)
                .map(|(output, snap)| geometry::snapped(self.usable_area(&output), snap))
        };
        match area {
            Some(area) => {
                let target = rectangle(area);
                let current = self
                    .preview
                    .as_ref()
                    .filter(|shown| &shown.window == window);
                if current.is_none_or(|shown| shown.hint.target != target) {
                    let start = self.animations.begin(motion::STATE);
                    let (hint, since) = match current {
                        Some(shown) => (shown.hint.redirect(target, start), shown.since),
                        None => (crate::anim::Hint::new(target), start),
                    };
                    self.preview = Some(Preview {
                        window: window.clone(),
                        hint,
                        since,
                    });
                }
            }
            None => self.preview = None,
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
                    group.remove(own);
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
            self.mosaic.groups.insert((workspace, output.name()), tree);
        } else if let Some((output, snap)) = self.edge_at(at) {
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
        let sizes = Self::sizes(self.space.elements());
        let key = (self.workspaces.key(), output.name());
        if let Some(tree) = self.mosaic.groups.get_mut(&key) {
            tree.resize(id(window), pulled, frame, area, GAP, &sizes);
        }
    }
}
