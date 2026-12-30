// SPDX-License-Identifier: GPL-3.0-or-later
//! The dock gives way: it slides off the screen while the window in use needs its place, and
//! comes back when the pointer pushes against the bottom edge.

use std::time::Instant;

use nodalia_theme::motion;
use smithay::{
    desktop::{LayerSurface, layer_map_for_output},
    output::Output,
    utils::{Logical, Point, Rectangle},
    wayland::compositor::{self, RectangleKind, SurfaceAttributes},
};

use crate::{anim, state::State, windows::memory};

pub const NAMESPACE: &str = "dock";
/// The bar's, which like the dock has a surface on every screen.
pub const BAR: &str = "panel";
/// The round of its corners, as the shell draws them.
pub const RADIUS: i32 = 18;

/// How near the bottom edge the pointer has to be to call the dock back.
const EDGE: f64 = 2.0;
/// How far around the dock the pointer may stray without sending it away.
const SLACK: i32 = 8;

type Area = Rectangle<i32, Logical>;

/// Whether the pointer keeps the dock out. `answering` is where the dock takes the pointer,
/// and both are measured from the screen's corner.
pub fn revealed(was: bool, pointer: Point<f64, Logical>, screen: Area, answering: Area) -> bool {
    let slack = if was { SLACK } else { 0 };
    let left = f64::from(answering.loc.x - slack);
    let right = f64::from(answering.loc.x + answering.size.w + slack);
    let top = if was {
        f64::from(answering.loc.y - slack)
    } else {
        f64::from(screen.loc.y + screen.size.h) - EDGE
    };
    pointer.x >= left && pointer.x < right && pointer.y >= top
}

/// Where the dock is on its way off the screen.
#[derive(Default)]
pub struct Hiding {
    hidden: bool,
    /// When it last turned round, and how far gone it was then.
    since: Option<Instant>,
    from: f64,
}

/// The dock of one screen: each gives way, and is called back, on its own.
#[derive(Default)]
pub struct Docked {
    hiding: Hiding,
    revealed: bool,
    /// The window in use lies where the dock is.
    covered: bool,
}

impl Docked {
    /// A fullscreen client owns the edge. Avoid starting invisible dock
    /// animations while aiming or scrolling in a game on this output.
    fn follow(
        &mut self,
        pointer: Option<Point<f64, Logical>>,
        screen: Area,
        answering: Area,
        fullscreen: bool,
        overview: bool,
    ) {
        self.revealed = (!fullscreen || overview)
            && pointer.is_some_and(|at| {
                screen.to_f64().contains(at) && revealed(self.revealed, at, screen, answering)
            });
    }
}

impl Hiding {
    pub fn hidden(&self) -> bool {
        self.hidden
    }

    /// Turns it round if that is a change. `since` is nothing with animations off.
    pub fn turn(&mut self, hidden: bool, since: Option<Instant>) -> bool {
        if hidden == self.hidden {
            return false;
        }
        self.from = self.gone(since.unwrap_or_else(Instant::now));
        self.hidden = hidden;
        self.since = since;
        true
    }

    /// From 0, in its place, to 1, off the screen.
    pub fn gone(&self, now: Instant) -> f64 {
        let to = f64::from(u8::from(self.hidden));
        self.since
            .and_then(|since| anim::progress(since, now, motion::PANEL))
            .map_or(to, |done| self.from + (to - self.from) * done)
    }
}

/// Build one cap, fill the straight centre in one step and reflect the cap.
/// Merge neighbouring rows with identical widths, including across the equator.
pub fn rounded(area: Area, radius: i32) -> Vec<Area> {
    if area.size.is_empty() {
        return Vec::new();
    }
    let radius = radius.clamp(0, (area.size.w / 2).min(area.size.h / 2));
    if radius == 0 {
        return vec![area];
    }
    let mut strips: Vec<Area> = Vec::with_capacity((2 * radius + 1) as usize);
    let r = f64::from(radius);
    for row in 0..radius {
        let rise = r - f64::from(row) - 0.5;
        let inset = (r - (r * r - rise * rise).sqrt()).ceil() as i32;
        let left = area.loc.x + inset;
        match strips.last_mut() {
            Some(last) if last.loc.x == left => last.size.h += 1,
            _ => strips.push(Rectangle::new(
                (left, area.loc.y + row).into(),
                (area.size.w - 2 * inset, 1).into(),
            )),
        }
    }
    let mut reflect = strips.len();
    let centre = area.size.h - 2 * radius;
    if centre > 0 {
        strips.push(Rectangle::new(
            (area.loc.x, area.loc.y + radius).into(),
            (area.size.w, centre).into(),
        ));
    } else {
        reflect -= 1;
        strips[reflect].size.h *= 2;
    }
    for i in (0..reflect).rev() {
        let mut strip = strips[i];
        strip.loc.y = area.loc.y + area.size.h - (strip.loc.y - area.loc.y) - strip.size.h;
        strips.push(strip);
    }
    strips
}

/// The dock's visible body and everywhere it takes the pointer, measured from the screen's
/// corner. The first rectangle of its input region is the body; without a region all of it is.
pub fn places(surface: &LayerSurface, whole: Area) -> (Area, Area) {
    let region = compositor::with_states(surface.wl_surface(), |states| {
        states
            .cached_state
            .get::<SurfaceAttributes>()
            .current()
            .input_region
            .clone()
    });
    let mut added = region
        .iter()
        .flat_map(|region| &region.rects)
        .filter(|(kind, _)| matches!(kind, RectangleKind::Add))
        .map(|(_, rect)| Rectangle::new(rect.loc + whole.loc, rect.size));
    let Some(body) = added.next() else {
        return (whole, whole);
    };
    (body, added.fold(body, Area::merge))
}

/// Independent blur masks. Never turn a full-size desktop into a frosted
/// overlay. Bound both the number and size of hints from a layer client.
pub fn widget_bodies(surface: &LayerSurface, whole: Area) -> Vec<Area> {
    compositor::with_states(surface.wl_surface(), |states| {
        let mut attributes = states.cached_state.get::<SurfaceAttributes>();
        let region = attributes.current().input_region.as_ref();
        region
            .into_iter()
            .flat_map(|r| &r.rects)
            .take(32)
            .filter(|(kind, r)| {
                matches!(kind, RectangleKind::Add) && (2..=540).contains(&r.size.w) && r.size.h >= 2
            })
            .filter(|(_, r)| {
                r.loc.x >= 0
                    && r.loc.y >= 0
                    && r.loc.x.saturating_add(r.size.w) <= whole.size.w
                    && r.loc.y.saturating_add(r.size.h) <= whole.size.h
            })
            .map(|(_, r)| Rectangle::new(r.loc + whole.loc, r.size))
            .filter(|r| *r != whole)
            .collect()
    })
}

impl State {
    /// The dock's body and where it answers on a screen, if it is there.
    pub fn dock_places(&self, output: &Output) -> Option<(Area, Area)> {
        let map = layer_map_for_output(output);
        let surface = map.layers().find(|layer| layer.namespace() == NAMESPACE)?;
        let whole = map.layer_geometry(surface)?;
        Some(places(surface, whole))
    }

    /// How far down from its place the dock is drawn, in logical pixels, and whether it is
    /// altogether gone.
    pub fn dock_drop(&self, output: &Output) -> (i32, bool) {
        let gone = self
            .docks
            .get(output)
            .map_or(0.0, |dock| dock.hiding.gone(self.animations.frame.at));
        let (Some((body, _)), Some(screen)) =
            (self.dock_places(output), self.space.output_geometry(output))
        else {
            return (0, false);
        };
        let distance = f64::from(screen.size.h - body.loc.y);
        ((distance * gone).round() as i32, gone >= 1.0)
    }

    /// Whether a screen's dock is out of the way, or on its way there.
    pub fn dock_hidden(&self, output: &Output) -> bool {
        self.docks
            .get(output)
            .is_some_and(|dock| dock.hiding.hidden())
    }

    /// Whether the window in use lies where a screen's dock is.
    pub fn dock_covered(&self, output: &Output) -> bool {
        self.docks.get(output).is_some_and(|dock| dock.covered)
    }

    /// Looks whether a dock has to get out of the way or come back.
    pub fn refresh_dock(&mut self) {
        let outputs: Vec<Output> = self.space.outputs().cloned().collect();
        for output in outputs {
            self.refresh_dock_of(&output);
        }
    }

    fn refresh_dock_of(&mut self, output: &Output) {
        let Some((body, answering)) = self.dock_places(output) else {
            if let Some(dock) = self.docks.get_mut(output) {
                dock.revealed = false;
            }
            return;
        };
        let Some(screen) = self.space.output_geometry(output) else {
            return;
        };
        // The window in use is the one on top of this screen.
        let front = self
            .space
            .elements()
            .rev()
            .find(|window| self.output_of(window).as_ref() == Some(output));
        let fullscreen = front.is_some_and(|window| memory(window, |m| m.fullscreen));
        let covered = front
            .and_then(|window| {
                let at = self.space.element_location(window)? - screen.loc;
                Some(Rectangle::new(at, window.geometry().size))
            })
            .is_some_and(|window| window.overlaps(body));
        let pointer = self
            .seat
            .get_pointer()
            .map(|pointer| pointer.current_location() - screen.loc.to_f64());
        let here = Rectangle::from_size(screen.size);
        // The application view takes the whole screen; the overview keeps the dock at hand.
        let viewed = self.launcher_on(output) || self.setup_active();
        let overview = self.overview_open();

        let dock = self.docks.entry(output.clone()).or_default();
        let was_covered = std::mem::replace(&mut dock.covered, covered);
        dock.follow(pointer, here, answering, fullscreen, overview);
        let hidden = viewed || (!overview && (fullscreen || (covered && !dock.revealed)));
        if was_covered != covered {
            self.queue_redraw();
        }
        if hidden == self.dock_hidden(output) {
            return;
        }
        let since = self.animations.begin(motion::PANEL);
        if let Some(dock) = self.docks.get_mut(output) {
            dock.hiding.turn(hidden, since);
        }
        self.queue_redraw();
        self.refresh_pointer();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn area(x: i32, y: i32, w: i32, h: i32) -> Area {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    #[test]
    fn the_edge_calls_the_dock_and_leaving_it_sends_it_away() {
        let screen = area(0, 0, 1000, 800);
        let dock = area(300, 732, 400, 60);
        let at = |was, x, y| revealed(was, (x, y).into(), screen, dock);
        // Only the edge under it calls it.
        assert!(at(false, 500.0, 799.0));
        assert!(!at(false, 100.0, 799.0));
        assert!(!at(false, 500.0, 750.0));
        // Once out it stays while the pointer is on it or just around it, down to the edge.
        assert!(at(true, 500.0, 750.0));
        assert!(at(true, 500.0, 726.0));
        assert!(at(true, 500.0, 796.0));
        assert!(!at(true, 500.0, 700.0));
        assert!(!at(true, 280.0, 750.0));
    }

    #[test]
    fn fullscreen_owns_the_edge_until_overview_or_exit() {
        let screen = area(0, 0, 1000, 800);
        let body = area(300, 732, 400, 60);
        let edge = Some((500.0, 799.0).into());
        let mut dock = Docked::default();
        for (fullscreen, overview, expected) in [
            (false, false, true),
            (true, false, false),
            (true, true, true),
            (true, false, false),
            (false, false, true),
        ] {
            dock.follow(edge, screen, body, fullscreen, overview);
            assert_eq!(dock.revealed, expected);
        }
    }

    #[test]
    fn it_leaves_and_returns_from_where_it_is() {
        let start = Instant::now();
        let after = |ms| start + Duration::from_millis(ms);
        let mut dock = Hiding::default();
        assert!(!dock.turn(false, Some(start)));
        assert_eq!(dock.gone(start), 0.0);

        assert!(dock.turn(true, Some(start)));
        assert!(dock.hidden());
        assert!(dock.gone(start) < 0.001);
        let midway = dock.gone(after(60));
        assert!(midway > 0.0 && midway < 1.0);
        assert_eq!(dock.gone(after(2000)), 1.0);

        // Turned round halfway it starts from where it was, not from either end.
        assert!(dock.turn(false, Some(after(60))));
        assert!((dock.gone(after(60)) - midway).abs() < 0.001);
        assert_eq!(dock.gone(after(2000)), 0.0);

        // Without animations it is there at once.
        assert!(dock.turn(true, None));
        assert_eq!(dock.gone(start), 1.0);
    }

    #[test]
    fn reflected_strips_match_the_scanline_mask_including_tiny_pills() {
        for w in [1, 2, 5, 28, 47, 300] {
            for h in [1, 2, 3, 6, 27, 38, 39, 72, 1080] {
                for radius in [-1, 0, 1, 3, 18, 20, 200] {
                    let actual = rounded(area(-45, 70, w, h), radius);
                    let r = f64::from(radius.clamp(0, (w / 2).min(h / 2)));
                    let mut y = 0;
                    let mut previous = None;
                    for strip in actual {
                        assert_ne!(previous, Some(strip.size.w));
                        previous = Some(strip.size.w);
                        assert_eq!(strip.loc.y, 70 + y);
                        for _ in 0..strip.size.h {
                            let dy = (r - f64::from(y.min(h - 1 - y)) - 0.5).max(0.0);
                            let inset = (r - (r * r - dy * dy).sqrt()).ceil() as i32;
                            assert_eq!((strip.loc.x, strip.size.w), (inset - 45, w - 2 * inset));
                            y += 1;
                        }
                    }
                    assert_eq!(y, h);
                }
            }
        }
        assert!(rounded(area(0, 0, 23, 0), 3).is_empty());
    }

    #[test]
    fn rounded_strips_stay_inside_the_curve_and_fill_the_rest() {
        let whole = area(10, 20, 100, 60);
        let strips = rounded(whole, 18);
        assert!(strips.iter().all(|s| whole.contains_rect(*s)));
        // Every row once, in order, without gaps.
        let mut next = whole.loc.y;
        for strip in &strips {
            assert_eq!(strip.loc.y, next);
            next += strip.size.h;
        }
        assert_eq!(next, whole.loc.y + whole.size.h);
        // No corner of a strip is outside the circle of its corner.
        for strip in &strips {
            let top = strip.loc.y - whole.loc.y;
            let bottom = top + strip.size.h;
            let inset = f64::from(strip.loc.x - whole.loc.x);
            for y in [
                top.min(whole.size.h - top),
                bottom.min(whole.size.h - bottom),
            ] {
                if y < 18 {
                    let (dx, dy) = (18.0 - inset, 18.0 - f64::from(y));
                    assert!(dx.hypot(dy) <= 18.8, "{strip:?}");
                }
            }
        }
        // The middle is whole.
        assert!(strips.iter().any(|s| s.size.w == 100 && s.size.h >= 24));
        assert_eq!(rounded(whole, 0), [whole]);
    }
}
