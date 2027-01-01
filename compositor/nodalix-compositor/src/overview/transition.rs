// SPDX-License-Identifier: GPL-3.0-or-later
//! Continuous, reversible transitions in logical output coordinates. Surface
//! geometry and client focus are never changed by a preview.
use std::time::Instant;

use super::{Area, between};
use crate::anim;
use nodalia_theme::motion;

/// Settle immediately if the compositor did not start a motion clock.
#[derive(Clone, Copy, Debug)]
pub(super) struct Ramp {
    from: f64,
    pub target: f64,
    start: Option<Instant>,
}

impl Ramp {
    pub fn fixed(value: f64) -> Self {
        Self {
            from: value,
            target: value,
            start: None,
        }
    }

    pub fn at(self, now: Instant) -> f64 {
        self.start
            .and_then(|start| anim::progress(start, now, motion::STATE))
            .map_or(self.target, |fraction| {
                self.from + (self.target - self.from) * fraction
            })
    }

    pub fn set(&mut self, target: f64, start: Option<Instant>) {
        if self.target != target {
            self.from = start.map_or(target, |now| self.at(now));
            self.target = target;
            self.start = start;
        }
    }
}

/// Keep old previews only while they are shrinking back. Rapid Tab presses
/// can redirect a partially expanded window without a jump in scale.
#[derive(Debug)]
pub(super) struct Zoom<T>(Vec<(T, Ramp)>);

impl<T> Default for Zoom<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T: PartialEq> Zoom<T> {
    pub fn active(&self) -> Option<&T> {
        self.0
            .iter()
            .find(|(_, r)| r.target == 1.)
            .map(|(id, _)| id)
    }

    pub fn set(&mut self, selected: Option<T>, start: Option<Instant>) {
        for (id, ramp) in &mut self.0 {
            ramp.set(f64::from(Some(&*id) == selected.as_ref()), start);
        }
        if let Some(selected) = selected
            && self.active().is_none()
        {
            let mut r = Ramp::fixed(0.);
            r.set(1., start);
            self.0.push((selected, r));
        }
        if start.is_none() {
            self.0.retain(|(_, ramp)| ramp.target == 1.);
        }
    }

    pub fn prune(&mut self, now: Instant, exists: impl Fn(&T) -> bool) {
        self.0
            .retain(|(id, ramp)| exists(id) && (ramp.target > 0. || ramp.at(now) > 0.));
    }

    pub fn amount(&self, id: &T, now: Instant) -> f64 {
        self.0
            .iter()
            .find(|(k, _)| k == id)
            .map_or(0., |(_, r)| r.at(now))
    }

    pub fn dim(&self, now: Instant) -> f64 {
        self.0
            .iter()
            .map(|(_, r)| r.at(now))
            .sum::<f64>()
            .clamp(0., 1.)
    }
}

/// Retain rectangles only, never buffers or window handles. A second
/// close during reflow picks up from the last presented positions.
#[derive(Debug)]
pub(super) struct Reflow {
    from: std::collections::HashMap<u64, Area>,
    pub start: Instant,
}

impl Reflow {
    pub fn new(start: Instant, old: impl Iterator<Item = (u64, Area)>) -> Self {
        Self {
            from: old.collect(),
            start,
        }
    }

    pub fn sample(&self, id: u64, target: Area, now: Instant) -> Area {
        self.from
            .get(&id)
            .and_then(|from| {
                anim::progress(self.start, now, motion::STATE)
                    .map(|done| between(*from, target, done))
            })
            .unwrap_or(target)
    }

    pub fn place(&mut self, id: u64, from: Area) {
        self.from.insert(id, from);
    }
}

/// Fit the native window between the dock and workspace strip, including
/// monitors with negative origins. Do not magnify it past native resolution.
pub(super) fn enlarged(real: Area, free: Area) -> Area {
    let factor = (free.size.w / real.size.w.max(1.))
        .min(free.size.h / real.size.h.max(1.))
        .clamp(0., 1.);
    let size = real.size.upscale(factor);
    Area::new(
        (
            free.loc.x + (free.size.w - size.w) * 0.5,
            free.loc.y + (free.size.h - size.h) * 0.5,
        )
            .into(),
        size,
    )
}

pub(super) fn tile(real: Area, target: Area, free: Area, open: f64, zoom: f64) -> Area {
    let to = if zoom > 0. {
        between(target, enlarged(real, free), zoom)
    } else {
        target
    };
    between(real, to, open)
}

/// The slide and the mark use the same progress, including on reversal.
pub(super) fn active_strip(
    spaces: &[Area],
    active: usize,
    departing: Option<(usize, f32)>,
) -> Option<Area> {
    let target = *spaces.get(active)?;
    let Some((from, alpha)) = departing else {
        return Some(target);
    };
    let start = *spaces.get(from).unwrap_or(&target);
    Some(between(target, start, f64::from(alpha)))
}

/// Compress a dragged thumbnail about its grab point, even when crossing
/// from one monitor to a differently sized workspace strip.
pub(super) fn drop_scale(target: Area, workspace: Option<Area>) -> f64 {
    workspace.map_or(1., |space| {
        (space.size.w * 0.6 / target.size.w.max(1.))
            .min(space.size.h * 0.6 / target.size.h.max(1.))
            .clamp(0., 1.)
    })
}

pub(super) fn cycle(selected: Option<usize>, count: usize, back: bool) -> Option<usize> {
    if count == 0 {
        return None;
    }
    Some(match (selected.filter(|i| *i < count), back) {
        (Some(0) | None, true) => count - 1,
        (Some(i), true) => i - 1,
        (Some(i), false) => (i + 1) % count,
        (None, false) => 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Area {
        Area::new((x, y).into(), (w, h).into())
    }

    #[test]
    fn closing_twice_keeps_the_visible_positions_and_never_uses_another_clients_slot() {
        let a = rect(-900., 40., 200., 120.);
        let b = rect(-600., 160., 300., 180.);
        let start = Instant::now();
        let mid = start + Duration::from_millis(u64::from(motion::STATE.duration_ms) / 2);
        let mut flow = Reflow::new(start, [(27, a)].into_iter());
        let shown = flow.sample(27, b, mid);
        assert!(shown.loc.x > a.loc.x && shown.loc.x < b.loc.x);
        assert_eq!(flow.sample(28, b, mid), b);
        flow = Reflow::new(mid, [(27, shown)].into_iter());
        assert_eq!(flow.sample(27, a, mid), shown);
        assert_eq!(flow.sample(27, a, mid + Duration::from_secs(1)), a);
    }

    #[test]
    fn preview_fits_the_selected_output_without_distorting_the_client() {
        let free = rect(-1890., -220., 1800., 860.);
        let real = rect(-1760., -100., 2200., 1100.);
        let slot = rect(-1820., 120., 480., 240.);
        assert_eq!(tile(real, slot, free, 0., 1.), real);
        assert_eq!(tile(real, slot, free, 1., 0.), slot);
        assert_eq!(
            tile(real, slot, free, 1., 1.),
            rect(-1850., -220., 1720., 860.)
        );
        assert_eq!(enlarged(slot, free).size, slot.size);
        let mut last = slot.size.w;
        for i in 1..=100 {
            let at = tile(real, slot, free, 1., f64::from(i) / 100.);
            assert!(at.size.w >= last && (at.size.w / at.size.h - 2.).abs() < 1e-8);
            last = at.size.w;
        }
    }

    #[test]
    fn tab_reverses_from_the_visible_sizes_and_closed_clients_do_not_linger() {
        let mut zoom = Zoom::default();
        let now = Instant::now();
        let half = now + Duration::from_millis(u64::from(motion::STATE.duration_ms) / 2);
        zoom.set(Some(4), Some(now));
        let initial = zoom.amount(&4, half);
        assert!(initial > 0. && initial < 1.);
        zoom.set(Some(5), Some(half));
        assert_eq!(zoom.amount(&4, half), initial);
        assert_eq!(zoom.amount(&5, half), 0.);
        zoom.set(Some(4), Some(half));
        assert_eq!(zoom.amount(&4, half), initial);
        assert_eq!(zoom.active(), Some(&4));
        zoom.prune(half, |id| *id != 4);
        assert_eq!(zoom.active(), None);
        zoom.prune(now + Duration::from_secs(1), |_| true);
        assert!(zoom.0.is_empty());
    }

    #[test]
    fn disabled_animation_is_immediate_and_releases_old_previews() {
        let mut zoom = Zoom::default();
        let now = Instant::now();
        zoom.set(Some(0), None);
        assert_eq!(zoom.amount(&0, now), 1.);
        zoom.set(Some(2), None);
        assert_eq!(zoom.0.len(), 1);
        assert_eq!(zoom.amount(&0, now), 0.);
        zoom.set(None, None);
        assert_eq!(zoom.dim(now), 0.);
        assert!(zoom.0.is_empty());
    }

    #[test]
    fn drag_scaling_is_bounded_reversible_and_stops_at_every_refresh_rate() {
        let source = rect(50., 40., 640., 360.);
        let small = drop_scale(source, Some(rect(-50., 0., 160., 90.)));
        assert_eq!(small, 0.15);
        for hz in [60, 90, 120, 144, 240] {
            let start = Instant::now();
            let mut r = Ramp::fixed(1.);
            r.set(small, Some(start));
            let mut prev = 1.;
            for i in 0..=hz {
                let t = start + Duration::from_secs_f64(f64::from(i) / f64::from(hz));
                let at = r.at(t);
                assert!(at <= prev + 1e-8 && at >= small - 1e-8);
                prev = at;
            }
            assert_eq!(prev, small);
            r.set(drop_scale(source, None), None);
            assert_eq!(r.at(start), 1.);
        }
    }

    #[test]
    fn workspace_mark_and_keyboard_wrap_are_safe_with_no_items() {
        let a = rect(-600., 10., 140., 70.);
        let b = rect(-440., 10., 140., 70.);
        assert_eq!(
            active_strip(&[a, b], 1, Some((0, 0.5))).unwrap().loc.x,
            -520.
        );
        assert_eq!(active_strip(&[a], 0, Some((12, 0.7))), Some(a));
        assert_eq!(active_strip(&[], 0, None), None);
        assert_eq!(cycle(Some(0), 3, true), Some(2));
        assert_eq!(cycle(Some(2), 3, false), Some(0));
        assert_eq!(cycle(None, 3, true), Some(2));
        assert_eq!(cycle(None, 0, false), None);
    }
}
