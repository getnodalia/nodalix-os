// SPDX-License-Identifier: GPL-3.0-or-later
//! Three fingers move the scene. The workspace and focus change only on release.

use smithay::{
    desktop::layer_map_for_output,
    wayland::{
        pointer_constraints::with_pointer_constraint, shell::wlr_layer::KeyboardInteractivity,
    },
};

use crate::{State, workspaces::Workspaces};

// Libinput motion units, independent of monitor resolution and scale.
const SLOP: f64 = 12.;
const TRAVEL: f64 = 260.;
const FLICK_US: u64 = 80_000;
const X: usize = 0;
const Y: usize = 1;

#[derive(Default)]
pub struct Swipe(Option<Gesture>);

struct Gesture {
    device: String,
    overview: bool,
    reverse: bool,
    origin: u64,
    before: Option<u64>,
    after: Option<u64>,
    axis: Option<usize>,
    distance: [f64; 2],
    speed: [f64; 2],
    last: u64,
}

#[derive(Debug, PartialEq)]
enum Target {
    Workspace { key: u64, forward: bool },
    Overview,
}

impl Swipe {
    pub(crate) fn valid<T>(&self, spaces: &Workspaces<T>) -> bool {
        self.0.as_ref().is_none_or(|g| g.valid(spaces))
    }
}

impl Gesture {
    fn new<T>(
        device: String,
        now: u64,
        overview: bool,
        reverse: bool,
        spaces: &Workspaces<T>,
    ) -> Self {
        let at = spaces.active();
        Self {
            device,
            overview,
            reverse,
            origin: spaces.key(),
            before: at.checked_sub(1).and_then(|i| spaces.key_at(i)),
            after: spaces.key_at(at + 1),
            axis: None,
            distance: [0.; 2],
            speed: [0.; 2],
            last: now,
        }
    }

    fn update(&mut self, now: u64, mut delta: [f64; 2]) -> bool {
        if self.reverse {
            delta[X] = -delta[X];
        }
        let us = now.saturating_sub(self.last);
        self.last = now;
        for (i, d) in delta.into_iter().enumerate() {
            self.distance[i] += d;
            if !self.distance[i].is_finite() {
                return false;
            }
            // Low-pass speed in motion units per millisecond. Stale or
            // unordered samples still count for distance, never for a flick.
            self.speed[i] = if (1..=FLICK_US).contains(&us) {
                let old = if d.abs() > 2. && d * self.speed[i] < 0. {
                    0.
                } else {
                    self.speed[i]
                };
                (25. * old + d) / (25. + us as f64 / 1000.)
            } else {
                0.
            };
        }
        // Wait for a clear axis. Lock it, but let the user reverse on it.
        if self.axis.is_none() {
            let [x, y] = self.distance.map(f64::abs);
            if x.max(y) >= SLOP && x.max(y) > 1.3 * x.min(y) {
                self.axis = Some(if x > y { X } else { Y });
            }
        }
        true
    }

    fn target(&self) -> Option<Target> {
        let axis = self.axis?;
        let d = self.distance[axis];
        if d.abs() <= SLOP {
            return None;
        }
        if axis == Y {
            // Up opens, down closes. Continuing in the same direction is inert.
            return ((d > 0.) == self.overview).then_some(Target::Overview);
        }
        let forward = d < 0.;
        let key = if forward { self.after } else { self.before }?;
        Some(Target::Workspace { key, forward })
    }

    fn valid<T>(&self, spaces: &Workspaces<T>) -> bool {
        // Removing a workspace can renumber both endpoints. Never let a
        // replacement in the same slot inherit a pending gesture.
        if self.origin != spaces.key() {
            return false;
        }
        match self.target() {
            Some(Target::Workspace { key, forward }) => {
                let at = spaces
                    .active()
                    .checked_add_signed(if forward { 1 } else { -1 });
                at.and_then(|i| spaces.key_at(i)) == Some(key)
            }
            _ => true,
        }
    }

    fn preview(&self) -> Option<(u64, bool, f64)> {
        if self.overview {
            return None;
        }
        let Target::Workspace { key, forward } = self.target()? else {
            return None;
        };
        let progress = ((self.distance[X].abs() - SLOP) / (TRAVEL - SLOP)).min(1.);
        Some((key, forward, progress))
    }

    fn release(self, now: u64, cancelled: bool) -> Option<Target> {
        if cancelled {
            return None;
        }
        let axis = self.axis?;
        let d = self.distance[axis];
        let speed = match now.checked_sub(self.last) {
            Some(age) if age <= FLICK_US => self.speed[axis] * d.signum(),
            _ => 0.,
        };
        // A short deliberate flick counts, a quick pull back cancels even
        // after passing the distance threshold. Never switch on motion alone.
        if speed >= -0.65 && (d.abs() >= 112. || (d.abs() >= 40. && speed >= 0.75)) {
            self.target()
        } else {
            None
        }
    }
}

impl State {
    pub(crate) fn interrupt_swipe(&mut self) {
        self.swipe.0 = None;
        if self.animations.clear_workspace_preview() {
            self.queue_redraw();
        }
    }

    fn swipe_allowed(&self) -> bool {
        if self.lock.locked
            || self.switcher_open()
            || self.taken_button.is_some()
            || self.carried.is_some()
            || self.setup_active()
            || self.seat.get_keyboard().is_some_and(|k| k.is_grabbed())
        {
            return false;
        }
        let Some(pointer) = self.seat.get_pointer() else {
            return false;
        };
        // Fullscreen alone doesn't reserve gestures. A grab or an active
        // confinement/lock on the pointer does, including in games.
        if pointer.is_grabbed()
            || pointer.current_focus().is_some_and(|surface| {
                with_pointer_constraint(&surface, &pointer, |c| c.is_some_and(|c| c.is_active()))
            })
        {
            return false;
        }
        // Covers the launcher, quick settings, authentication and capture,
        // while leaving the permanent top bar and dock alone.
        !self.space.outputs().any(|output| {
            layer_map_for_output(output).layers().any(|layer| {
                layer.cached_state().keyboard_interactivity == KeyboardInteractivity::Exclusive
            })
        })
    }

    pub(super) fn swipe_begin(&mut self, device: String, now: u64, fingers: u32) {
        self.interrupt_swipe();
        if fingers == 3 && self.multitasking.prefs.workspace_gestures && self.swipe_allowed() {
            self.tap = None;
            self.swipe.0 = Some(Gesture::new(
                device,
                now,
                self.overview_open(),
                self.multitasking.prefs.reverse_swipe,
                &self.workspaces,
            ));
        }
    }

    fn take_swipe(&mut self, device: &str) -> Option<Gesture> {
        let gesture = self.swipe.0.take_if(|g| g.device == device)?;
        if gesture.overview != self.overview_open()
            || !self.swipe_allowed()
            || !gesture.valid(&self.workspaces)
        {
            self.interrupt_swipe();
            return None;
        }
        Some(gesture)
    }

    pub(super) fn swipe_update(&mut self, device: &str, now: u64, delta: [f64; 2]) {
        let Some(mut gesture) = self.take_swipe(device) else {
            return;
        };
        if !gesture.update(now, delta) || !gesture.valid(&self.workspaces) {
            self.interrupt_swipe();
            return;
        }
        let changed = match gesture.preview() {
            Some((key, forward, progress)) => {
                self.animations.preview_workspace(key, forward, progress)
            }
            None => self.animations.clear_workspace_preview(),
        };
        self.swipe.0 = Some(gesture);
        if changed {
            self.queue_redraw();
        }
    }

    pub(super) fn swipe_end(&mut self, device: &str, now: u64, cancelled: bool) {
        let Some(gesture) = self.take_swipe(device) else {
            return;
        };
        match gesture.release(now, cancelled) {
            Some(Target::Workspace { key, .. }) => {
                if let Some(to) = self.workspaces.index_for_key(key) {
                    self.switch_workspace(to);
                }
            }
            Some(Target::Overview) => self.toggle_overview(),
            None => {
                if self.animations.cancel_workspace_preview() {
                    self.queue_redraw();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Target::{Overview, Workspace};

    fn middle() -> Workspaces<u8> {
        let mut spaces = Workspaces::default();
        spaces.tidy(true);
        spaces.switch(1, vec![1]);
        spaces.tidy(true);
        spaces
    }

    fn begin(overview: bool) -> Gesture {
        Gesture::new("pad".into(), 0, overview, false, &middle())
    }

    #[test]
    fn reversing_only_mirrors_horizontal_navigation_including_flicks() {
        for [x, y] in [[105., 1.], [-80., 2.], [1., -90.], [0., 95.]] {
            let mut natural = begin(y > 0.);
            let mut flipped = Gesture::new("pad".into(), 0, y > 0., true, &middle());
            assert!(natural.update(10_000, [-x, y]));
            assert!(flipped.update(10_000, [x, y]));
            assert!(natural.target().is_some());
            assert_eq!(natural.target(), flipped.target());
            assert_eq!(natural.speed, flipped.speed);
            assert_eq!(natural.preview(), flipped.preview());
        }
    }

    #[test]
    fn diagonal_motion_waits_for_an_axis_and_keeps_it() {
        let mut g = begin(false);
        assert!(g.update(8_000, [-9., 1.]));
        assert_eq!(g.axis, None);
        g.update(16_000, [-60., -65.]);
        assert_eq!(g.preview(), None);
        g.update(24_000, [-62., 2.]);
        let (key, forward, progress) = g.preview().unwrap();
        assert_eq!((key, forward), (2, true));
        assert!((0.4..0.6).contains(&progress));
        g.update(80_000, [-4., -270.]);
        assert_eq!(g.release(100_000, false), Some(Workspace { key, forward }));
    }

    #[test]
    fn reversing_tracks_back_to_zero_then_previews_the_other_side() {
        let mut g = begin(false);
        g.update(50_000, [-150., 0.]);
        assert!(g.preview().is_some());
        g.update(110_000, [145., 0.]);
        assert_eq!(g.preview(), None);
        g.update(180_000, [300., 0.]);
        assert_eq!(g.preview(), Some((0, false, 1.)));
        assert_eq!(
            g.release(185_000, false),
            Some(Workspace {
                key: 0,
                forward: false
            })
        );
    }

    #[test]
    fn long_swipes_stop_at_the_neighbour_and_never_wrap() {
        let mut spaces = middle();
        spaces.switch(0, vec![2]);
        for (dx, expected) in [
            (500., None),
            (
                -900.,
                Some(Workspace {
                    key: 1,
                    forward: true,
                }),
            ),
        ] {
            let mut g = Gesture::new("pad".into(), 0, false, false, &spaces);
            g.update(300_000, [dx, 0.]);
            assert_eq!(g.release(350_000, false), expected);
        }
        spaces.switch(2, vec![1]);
        let mut g = Gesture::new("pad".into(), 0, false, false, &spaces);
        g.update(60_000, [-500., 0.]);
        assert_eq!(g.preview(), None);
        assert_eq!(g.release(80_000, false), None);
    }

    #[test]
    fn a_flick_needs_both_distance_and_recent_velocity() {
        let release = |dx, at, end| {
            let mut g = begin(false);
            g.update(at, [dx, 0.]);
            g.release(end, false)
        };
        assert_eq!(release(-30., 5_000, 6_000), None);
        assert_eq!(release(-60., 250_000, 260_000), None);
        assert_eq!(release(-60., 30_000, 200_000), None);
        assert_eq!(release(-60., 30_000, 20_000), None);
        assert_eq!(release(-60., 0, 0), None);
        assert_eq!(
            release(-60., 30_000, 35_000),
            Some(Workspace {
                key: 2,
                forward: true
            })
        );
    }

    #[test]
    fn cancelled_invalid_and_fast_pullbacks_do_not_commit() {
        let mut g = begin(false);
        g.update(30_000, [190., 0.]);
        assert_eq!(g.release(35_000, true), None);
        let mut g = begin(false);
        g.update(30_000, [-200., 0.]);
        g.update(50_000, [65., 0.]);
        assert_eq!(g.release(60_000, false), None);
        for invalid in [f64::INFINITY, f64::NAN] {
            assert!(!begin(false).update(20_000, [-140., invalid]));
        }
    }

    #[test]
    fn overview_only_opens_upwards_and_never_previews_a_horizontal_move() {
        for open in [false, true] {
            for dy in [-150., 150.] {
                let mut g = begin(open);
                g.update(200_000, [2., dy]);
                assert_eq!(g.preview(), None);
                assert_eq!(
                    g.release(220_000, false),
                    ((dy > 0.) == open).then_some(Overview)
                );
            }
        }
        let mut g = begin(true);
        g.update(60_000, [150., 0.]);
        assert_eq!(g.preview(), None);
        assert_eq!(
            g.release(70_000, false),
            Some(Workspace {
                key: 0,
                forward: false
            })
        );
    }

    #[test]
    fn renumbering_is_safe_but_replacing_the_target_or_origin_invalidates() {
        let mut spaces = middle();
        let mut g = begin(false);
        g.update(50_000, [-150., 0.]);
        let swipe = Swipe(Some(g));
        spaces.retain(|_| false);
        spaces.tidy(true);
        assert_eq!(spaces.active(), 0);
        assert!(swipe.valid(&spaces));
        spaces.tidy(false);
        spaces.tidy(true);
        assert_ne!(spaces.key_at(1), Some(2));
        assert!(!swipe.valid(&spaces));
        let mut spaces = middle();
        spaces.switch(2, vec![2]);
        assert!(!Swipe(Some(begin(false))).valid(&spaces));
        assert!(Swipe::default().valid(&spaces));
    }
}
