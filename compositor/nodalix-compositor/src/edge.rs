// SPDX-License-Identifier: GPL-3.0-or-later
//! Hold a moving window against an outside edge, then release to take it
//! to another desktop. Quick releases still use the ordinary snap picker.
mod intent;
mod preview;

use std::time::{Duration, Instant};

use nodalia_theme::motion;
use smithay::{
    desktop::{Window, layer_map_for_output},
    output::Output,
    reexports::calloop::{
        RegistrationToken,
        timer::{TimeoutAction, Timer},
    },
    utils::{IsAlive, Logical, Point, Rectangle},
    wayland::shell::wlr_layer::KeyboardInteractivity,
};

use crate::{
    State, anim,
    geometry::Area,
    mosaic::Landing,
    windows::{memory, rectangle},
};
use intent::Route;

/// A short brush with an edge should show only the normal snap. The
/// timer, not the last rendered frame, decides which action is available.
fn cue(since: Instant, at: Instant, hold: Duration, animated: bool, ready: bool) -> (f64, f64) {
    if ready {
        return (1., 1.);
    }
    if !animated {
        return (0., 1.);
    }
    let delay = Duration::from_millis(70);
    let elapsed = at.saturating_duration_since(since);
    let progress = (elapsed.as_secs_f64() / hold.as_secs_f64()).min(0.99);
    let reveal = if elapsed <= delay {
        0.
    } else {
        anim::progress(since + delay, at, motion::ENTER).unwrap_or(1.)
    };
    (progress, reveal)
}

pub(super) struct Preview<'a> {
    pub right: bool,
    pub number: usize,
    pub progress: f64,
    pub ready: bool,
    pub reveal: f64,
    pub overflow: bool,
    pub landing: Area,
    pub windows: &'a [Area],
}

struct Hover {
    output: Output,
    route: Route,
    landing: Landing,
    since: Instant,
    hold: Duration,
    timer: Option<RegistrationToken>,
}

struct Release {
    window: Window,
    from: Rectangle<i32, Logical>,
    at: Point<f64, Logical>,
    target: Option<(Output, Route)>,
}

struct Flight {
    window: Window,
    output: Output,
    origin: u64,
    target: u64,
    start: Rectangle<i32, Logical>,
    end: Rectangle<i32, Logical>,
}

#[derive(Default)]
pub struct EdgeDrag {
    hover: Option<Hover>,
    cancelled: bool,
    pending: Option<Release>,
    // Draw this surface above the two sliding desktops until they settle.
    flight: Option<Flight>,
}

impl State {
    fn can_transfer(&self, window: &Window) -> bool {
        if self.lock.locked
            || self.setup_active()
            || self.overview_open()
            || self.switcher_open()
            || self.launcher_open()
            || !window.alive()
            || self.space.element_location(window).is_none()
            || self.seat.get_keyboard().is_some_and(|k| k.is_grabbed())
            || memory(window, |m| m.fullscreen || m.installer)
        {
            return false;
        }
        let Some(top) = window.toplevel() else {
            return false;
        };
        // A modal and its parent must never end up on opposite desktops.
        top.parent().is_none()
            && !self
                .space
                .elements()
                .chain(&self.pending)
                .any(|w| w.toplevel().and_then(|t| t.parent()).as_ref() == Some(top.wl_surface()))
            && !self.space.outputs().any(|output| {
                layer_map_for_output(output).layers().any(|layer| {
                    layer.cached_state().keyboard_interactivity == KeyboardInteractivity::Exclusive
                })
            })
    }

    fn edge_at(
        &self,
        at: Point<f64, Logical>,
        previous: Option<(&Output, bool)>,
    ) -> Option<(Output, bool)> {
        let output = self.space.output_under(at).next()?;
        let r = self.space.output_geometry(output)?;
        let screen = Area {
            x: r.loc.x,
            y: r.loc.y,
            width: r.size.w,
            height: r.size.h,
        };
        let holding = previous
            .filter(|(o, _)| *o == output)
            .map(|(_, right)| right);
        let right = intent::edge(
            screen,
            self.usable_area(output),
            (at.x.floor() as i32, at.y.floor() as i32),
            holding,
            |x, y| {
                self.space
                    .output_under((f64::from(x), f64::from(y)))
                    .any(|o| o != output)
            },
        )?;
        Some((output.clone(), right))
    }

    fn clear_edge_hover(&mut self) {
        if let Some(hover) = self.edge_drag.hover.take() {
            if let Some(token) = hover.timer {
                self.loop_handle.remove(token);
            }
            self.queue_redraw();
        }
    }

    fn safe_origin(&self, mut from: Rectangle<i32, Logical>) -> Rectangle<i32, Logical> {
        // The source connector may have gone away during the hold.
        if !self.space.outputs().any(|o| {
            self.space
                .output_geometry(o)
                .is_some_and(|s| s.overlaps(from))
        }) && let Some(output) = self.space.outputs().next()
        {
            from.loc =
                crate::geometry::placement(self.usable_area(output), from.size.w, from.size.h, 0)
                    .into();
        }
        from
    }

    pub fn end_edge_drag(&mut self, window: &Window, origin: Point<i32, Logical>) {
        // A forced end (lock, unplug, overview) has no button release.
        if self.edge_drag.pending.is_none()
            && (self.edge_drag.hover.is_some() || self.edge_drag.cancelled)
            && window.alive()
            && self.space.element_location(window).is_some()
        {
            let from = self.safe_origin(Rectangle::new(origin, window.geometry().size));
            self.space.map_element(window.clone(), from.loc, false);
        }
        self.reset_edge();
    }

    pub fn reset_edge(&mut self) {
        self.clear_edge_hover();
        self.edge_drag.cancelled = false;
    }

    /// Escape consumes the same key press and release as the snap guide.
    /// A cancelled hold cannot silently turn into a half-screen snap.
    pub fn dismiss_edge(&mut self) -> bool {
        if self.edge_drag.hover.is_none() && !self.edge_drag.cancelled {
            return false;
        }
        self.clear_edge_hover();
        self.edge_drag.cancelled = true;
        self.preview = None;
        self.mosaic.picker.cancel();
        true
    }

    /// Runs inside Smithay's pointer grab. Use only the supplied location.
    /// No calls here may query or release the pointer through the seat.
    pub fn edge_motion(&mut self, window: &Window, at: Point<f64, Logical>) -> bool {
        if self.edge_drag.cancelled {
            return true;
        }
        if !self.multitasking.prefs.edge_transfer {
            return false;
        }
        let previous = self
            .edge_drag
            .hover
            .as_ref()
            .map(|h| (&h.output, h.route.right));
        let Some((output, right)) = self.edge_at(at, previous) else {
            self.clear_edge_hover();
            return false;
        };
        if let Some(h) = &mut self.edge_drag.hover
            && h.output == output
            && h.route.right == right
        {
            if let Some(place) = self.space.element_location(window) {
                h.landing.follow(place.y);
            }
            return h.timer.is_none();
        }
        self.clear_edge_hover();
        let Some(route) = Route::adjacent(&self.workspaces, right) else {
            return false;
        };
        if !self.can_transfer(window) {
            return false;
        }
        let Some((route, landing)) = route.plan(&self.workspaces, |i| {
            self.plan_landing(window, &output, i, right)
        }) else {
            return false;
        };
        let since = Instant::now();
        let hold = self.multitasking.prefs.edge_delay;
        let timer = self
            .loop_handle
            .insert_source(Timer::from_duration(hold), |_, _, state| {
                state.arm_edge();
                TimeoutAction::Drop
            });
        let Ok(timer) = timer else {
            return false;
        };
        self.edge_drag.hover = Some(Hover {
            output,
            route,
            landing,
            since,
            hold,
            timer: Some(timer),
        });
        false
    }

    fn arm_edge(&mut self) {
        let Some(h) = self.edge_drag.hover.as_mut() else {
            return;
        };
        h.timer = None;
        let output = h.output.clone();
        let route = h.route;
        if let Some(window) = self.carried.as_ref()
            && self.can_transfer(window)
            && let Some(index) = route.resolve(&self.workspaces)
            && let Some(pointer) = self.seat.get_pointer()
            && self.edge_at(pointer.current_location(), Some((&output, route.right)))
                == Some((output.clone(), route.right))
            && let Some(landing) = self.plan_landing(window, &output, index, route.right)
            && let Some(h) = self.edge_drag.hover.as_mut()
        {
            h.landing = landing;
            self.preview = None;
            self.mosaic.picker.guide = None;
            self.queue_redraw();
        } else {
            self.dismiss_edge();
        }
    }

    pub fn edge_animating(&self) -> bool {
        self.animations.is_enabled()
            && self
                .edge_drag
                .hover
                .as_ref()
                .is_some_and(|h| h.timer.is_some())
    }

    fn edge_preview(&self, output: &Output) -> Option<Preview<'_>> {
        let hover = self.edge_drag.hover.as_ref()?;
        if *output != hover.output || self.lock.locked || self.carried.is_none() {
            return None;
        }
        let at = self.animations.frame.at;
        let ready = hover.timer.is_none();
        let (progress, reveal) = cue(
            hover.since,
            at,
            hover.hold,
            self.animations.is_enabled(),
            ready,
        );
        Some(Preview {
            right: hover.route.right,
            number: self
                .workspaces
                .destination_number(hover.route.resolve(&self.workspaces)?),
            progress,
            ready,
            reveal,
            overflow: hover.route.overflow(),
            landing: hover.landing.area,
            windows: &hover.landing.windows,
        })
    }

    /// Leave the grab before changing desktops. Smithay still holds the
    /// pointer mutex throughout its button callback, including unset().
    pub fn defer_edge_drop(
        &mut self,
        window: &Window,
        at: Point<f64, Logical>,
        from: Rectangle<i32, Logical>,
    ) -> bool {
        let target = self
            .edge_drag
            .hover
            .as_ref()
            .filter(|h| h.timer.is_none())
            .map(|h| (h.output.clone(), h.route));
        if target.is_none() && !self.edge_drag.cancelled {
            return false;
        }
        self.edge_drag.pending = Some(Release {
            window: window.clone(),
            from,
            at,
            target,
        });
        true
    }

    pub fn finish_edge_drop(&mut self) -> bool {
        let Some(Release {
            window,
            from,
            at,
            target,
        }) = self.edge_drag.pending.take()
        else {
            return false;
        };
        let Some(start) = self
            .space
            .element_geometry(&window)
            .filter(|_| window.alive())
        else {
            return true;
        };
        // The output, modal state and client constraints may have changed
        // since the last motion. Never substitute another destination.
        if let Some((output, route)) = target
            && self.can_transfer(&window)
            && self.edge_at(at, Some((&output, route.right))) == Some((output.clone(), route.right))
            && let Some(to) = route.resolve(&self.workspaces)
            && let Some(landing) = self.plan_landing(&window, &output, to, route.right)
        {
            let place = rectangle(landing.area);
            self.install_landing(landing, &window, &output);
            self.space.map_element(window.clone(), place.loc, true);
            self.edge_drag.flight = Some(Flight {
                origin: self.workspaces.key(),
                target: route.target,
                window: window.clone(),
                output,
                start,
                end: place,
            });
            self.move_to_workspace(&window, to);
            self.retile();
            // The flight already scales the current surface. A late configure
            // must not start a second resize at the end of the slide.
            self.begin_morph(&window);
        } else {
            let from = self.safe_origin(from);
            self.start_morph(&window, from);
            self.space.map_element(window, from.loc, true);
        }
        true
    }

    /// Until the target client commits its smaller buffer, the old rectangle
    /// might overlap another monitor more than the chosen one.
    pub fn landing_output(&self, wanted: &Window) -> Option<Output> {
        let flight = self.edge_drag.flight.as_ref()?;
        (flight.target == self.workspaces.key()
            && &flight.window == wanted
            && self.carried.is_none()
            && self.space.output_geometry(&flight.output).is_some())
        .then(|| flight.output.clone())
    }

    /// The moving surface has its own path in global coordinates. It shares
    /// the desktop clock, including the frame that exchanges the two spaces.
    pub fn edge_flight(&self) -> Option<(&Window, Rectangle<i32, Logical>)> {
        let flight = self.edge_drag.flight.as_ref()?;
        let (origin, remaining) = self.animations.frame.workspace_progress()?;
        (flight.target == self.workspaces.key() && origin == flight.origin).then(|| {
            (
                &flight.window,
                anim::between(flight.start, flight.end, 1. - remaining),
            )
        })
    }

    pub fn refresh_edge(&mut self) {
        if self.edge_flight().is_none() || self.carried.is_some() || self.lock.locked {
            self.edge_drag.flight = None;
        }
        if let Some(h) = &self.edge_drag.hover
            && (h.route.resolve(&self.workspaces).is_none()
                || self.space.output_geometry(&h.output).is_none()
                || self.carried.as_ref().is_none_or(|w| !w.alive()))
        {
            self.dismiss_edge();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOLD: Duration = crate::multitasking::DEFAULT_HOLD;

    #[test]
    fn preview_tracks_the_chosen_hold_but_waits_for_the_timer() {
        let start = Instant::now();
        for ms in [260, 420, 650] {
            let hold = Duration::from_millis(ms);
            assert_eq!(cue(start, start + hold / 2, hold, true, false).0, 0.5);
            assert!(cue(start, start + hold, hold, true, false).0 < 1.);
            assert_eq!(cue(start, start + hold, hold, true, true), (1., 1.));
        }
    }

    #[test]
    fn short_brushes_do_not_flash_a_second_picker_or_commit_early() {
        let start = Instant::now();
        for ms in [0, 20, 70] {
            let (amount, opacity) =
                cue(start, start + Duration::from_millis(ms), HOLD, true, false);
            assert!(amount < 1.);
            assert_eq!(opacity, 0.);
        }
        let halfway = cue(start, start + HOLD / 2, HOLD, true, false);
        assert_eq!(halfway.0, 0.5);
        assert!(halfway.1 > 0.);
        let delayed = cue(start, start + HOLD * 2, HOLD, true, false);
        assert!(delayed.0 < 1.);
        assert_eq!(cue(start, start + HOLD, HOLD, true, true), (1., 1.));
    }

    #[test]
    fn reduced_motion_keeps_the_same_hold_without_playback() {
        let start = Instant::now();
        assert_eq!(cue(start, start, HOLD, false, false), (0., 1.));
        assert_eq!(cue(start, start + HOLD, HOLD, false, false), (0., 1.));
        assert_eq!(cue(start, start + HOLD, HOLD, false, true), (1., 1.));
    }
}
