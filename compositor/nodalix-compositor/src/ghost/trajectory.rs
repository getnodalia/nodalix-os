// SPDX-License-Identifier: GPL-3.0-or-later
//! Window placement and opacity independent of the renderer and surface lifetime.
use std::time::Instant;

use nodalia_theme::motion;
use smithay::utils::{Logical, Rectangle};

use crate::anim::{self, Look, between};

type Area = Rectangle<i32, Logical>;

/// The client rectangle on the desktop, without any shadow or decoration.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub rect: Area,
    pub opacity: f32,
}

impl Pose {
    pub(super) fn open(rect: Area) -> Self {
        Self { rect, opacity: 1.0 }
    }

    pub(super) fn hidden(rect: Area) -> Self {
        Self { rect, opacity: 0.0 }
    }

    pub(super) fn scaled(mut self, look: Look) -> Self {
        let size = self.rect.size;
        let side = |n: i32| ((f64::from(n) * look.scale).round() as i32).max(1);
        let (w, h) = (side(size.w), side(size.h));
        self.rect.loc.x += (size.w - w) / 2;
        self.rect.loc.y += (size.h - h) / 2;
        self.rect.size = (w, h).into();
        self.opacity *= look.opacity;
        self
    }

    /// Apply the entrance to the current moving client. A snap can begin
    /// before the opening animation has finished. Both transforms survive.
    pub(super) fn entering(self, look: Look) -> Self {
        if look == Look::STILL {
            return self;
        }
        let mut pose = self.scaled(look);
        pose.rect.loc.y += look.lift().round() as i32;
        pose
    }

    pub(crate) fn bounds(self, geometry: Area, bbox: Area) -> Area {
        picture_bounds(geometry, bbox, self.rect)
    }

    /// Follow an arc between the centres. Keep the centre between its
    /// endpoints even for a window almost touching the dock. Size follows a
    /// single parameter so the content never stretches during a fold.
    fn toward_dock(self, dock: Self, t: f64) -> Self {
        let mut rect = between(self.rect, dock.rect, t);
        let bend = t * (1.0 - t);
        let axis = |a: i32, b: i32, length: i32, end: i32, lead: f64| {
            let delta = f64::from(b) - f64::from(a);
            let centres = delta + 0.5 * (f64::from(end) - f64::from(length));
            a + (delta * t + lead * centres * bend).round() as i32
        };
        let a = self.rect;
        let b = dock.rect;
        rect.loc.x = axis(a.loc.x, b.loc.x, a.size.w, b.size.w, 0.32);
        rect.loc.y = axis(a.loc.y, b.loc.y, a.size.h, b.size.h, -0.46);
        // Retain contrast through the wide part of the arc, then dissolve
        // as the image converges on the dock.
        let fade = (t * t * t) as f32;
        Self {
            rect,
            opacity: self.opacity * (1.0 - fade) + dock.opacity * fade,
        }
    }

    pub(super) fn leaving(self, target: Option<Area>, done: f64) -> Self {
        match target {
            Some(target) => self.toward_dock(Self::hidden(target), done),
            None => self.entering(anim::leaving(done)),
        }
    }
}

/// When the user closes or minimises a partially restored window, the
/// snapshot is never shown larger than these two endpoints. Render only
/// the pixels it can actually display, including at fractional scales.
pub(super) fn snapshot_scale(scale: f64, client: Area, from: Area, target: Option<Area>) -> f64 {
    let end = target.unwrap_or(from);
    let ratio = |a: i32, b: i32, full: i32| f64::from(a.max(b).max(1)) / f64::from(full.max(1));
    let x = ratio(from.size.w, end.size.w, client.size.w);
    let y = ratio(from.size.h, end.size.h, client.size.h);
    scale * x.max(y).min(1.0)
}

/// Map the snapshot's outer pixels using the same client rectangle as the live
/// Wayland surfaces. A shadow must never become part of the restored client.
pub(super) fn picture_bounds(geometry: Area, bbox: Area, drawn: Area) -> Area {
    let scaled = |n: i32, before: i32, after: i32| {
        (f64::from(n) * f64::from(after) / f64::from(before.max(1))).round() as i32
    };
    let x = |n| scaled(n, geometry.size.w, drawn.size.w);
    let y = |n| scaled(n, geometry.size.h, drawn.size.h);
    let delta = bbox.loc - geometry.loc;
    Rectangle::new(
        (drawn.loc.x + x(delta.x), drawn.loc.y + y(delta.y)).into(),
        (x(bbox.size.w).max(1), y(bbox.size.h).max(1)).into(),
    )
}

#[derive(Clone, Copy)]
pub struct Morph {
    pub from: Pose,
    pub(super) restoring: bool,
    /// Identifies this resize so an earlier timer cannot release a newer one.
    pub(super) requested: Instant,
    /// Nothing while the program has not drawn at its new size.
    pub since: Option<Instant>,
}

impl Morph {
    /// Keep a pending resize still until the client has a buffer. Once
    /// finished there is no animation to sample on subsequent frames.
    pub(super) fn at(active: &mut Option<Self>, to: Area, at: Instant) -> Pose {
        let Some(morph) = *active else {
            return Pose::open(to);
        };
        let Some(since) = morph.since else {
            return morph.from;
        };
        if let Some(done) = anim::progress(since, at, motion::PANEL) {
            return morph.sample(to, done);
        }
        *active = None;
        Pose::open(to)
    }

    pub(super) fn sample(self, to: Area, done: f64) -> Pose {
        if self.restoring {
            Pose::open(to).toward_dock(self.from, 1.0 - done)
        } else {
            Pose {
                rect: between(self.from.rect, to, done),
                opacity: self.from.opacity + (1.0 - self.from.opacity) * done as f32,
            }
        }
    }
}

fn dock_target(
    screen: Rectangle<i32, Logical>,
    at: Rectangle<i32, Logical>,
) -> Rectangle<i32, Logical> {
    let (w, h) = ((at.size.w / 10).max(1), (at.size.h / 10).max(1));
    let x = screen.loc.x + (screen.size.w - w) / 2;
    let y = screen.loc.y + screen.size.h - 38 - h / 2;
    Rectangle::new((x, y).into(), (w, h).into())
}

pub(super) fn fold_target(screen: Area, body: Option<Area>, window: Area) -> Area {
    let mut target = dock_target(screen, window);
    if let Some(body) = body.and_then(|r| r.intersection(Area::from_size(screen.size)))
        && !body.size.is_empty()
    {
        target.loc = screen.loc + body.loc;
        target.loc.x += (body.size.w - target.size.w) / 2;
        target.loc.y += (body.size.h - target.size.h) / 2;
    }
    target
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn fold_arcs_are_reversible_and_never_overshoot_a_nearby_dock() {
        let client = Pose::open(Area::new((-1251, 120).into(), (883, 613).into()));
        let dock = Area::new((-720, 980).into(), (88, 61).into());
        let close = Area::new((-854, 397).into(), (88, 61).into());
        let centre = |r: Area| {
            (
                f64::from(r.loc.x) + 0.5 * f64::from(r.size.w),
                f64::from(r.loc.y) + 0.5 * f64::from(r.size.h),
            )
        };
        let (x, y) = centre(client.rect);
        let start = Instant::now();
        let restore = Morph {
            from: Pose::hidden(dock),
            restoring: true,
            requested: start,
            since: Some(start),
        };
        for hz in [60, 90, 120, 144, 240] {
            let mut last = client;
            for frame in 0..=hz / 2 {
                let at = start + Duration::from_secs_f64(f64::from(frame) / f64::from(hz));
                let t = anim::progress(start, at, motion::STATE).unwrap_or(1.);
                let shown = client.leaving(Some(dock), t);
                assert!(shown.opacity <= last.opacity);
                assert!(shown.rect.size.w <= last.rect.size.w);
                assert!(shown.rect.size.h <= last.rect.size.h);
                assert_eq!(shown, restore.sample(client.rect, 1. - t));
                let (u, v) = centre(client.leaving(Some(close), t).rect);
                assert!((u - x).abs() <= 1.5 && (v - y).abs() <= 1.5);
                last = shown;
            }
            assert_eq!(last, Pose::hidden(dock));
        }
        let mid = client.leaving(Some(dock), 0.5);
        let linear = between(client.rect, dock, 0.5);
        assert!(centre(mid.rect).0 > centre(linear).0);
        assert!(centre(mid.rect).1 < centre(linear).1);
        assert!(mid.opacity > 0.75);
    }

    #[test]
    fn snapping_an_opening_window_composes_the_entrance_once_even_on_redirect() {
        let first = Pose::open(Area::new((-1010, 170).into(), (840, 620).into()));
        let full = Area::new((-1440, 32).into(), (1440, 868).into());
        let next = Area::new((0, 32).into(), (960, 1048).into());
        let start = Instant::now();
        let mut active = Some(Morph {
            from: first,
            restoring: false,
            requested: start,
            since: None,
        });
        let at = start + Duration::from_millis(32);
        let opening = Look::entrance(Some(start), at);
        let waiting = Morph::at(&mut active, full, at).entering(opening);
        assert_eq!(waiting, first.entering(opening));
        assert!(waiting.opacity > 0. && waiting.opacity < 1.);
        active.as_mut().unwrap().since = Some(at);
        assert_eq!(Morph::at(&mut active, full, at).entering(opening), waiting);
        let turn = at + Duration::from_millis(61);
        let from = Morph::at(&mut active, full, turn);
        assert!(from.rect.size.w > first.rect.size.w);
        let look = Look::entrance(Some(start), turn);
        let shown = from.entering(look);
        active = Some(Morph {
            from,
            restoring: false,
            requested: turn,
            since: Some(turn),
        });
        assert_eq!(Morph::at(&mut active, next, turn).entering(look), shown);
        assert_eq!(shown.leaving(None, 0.), shown);
        let end = turn + Duration::from_millis(motion::PANEL.duration_ms.into());
        assert_eq!(Morph::at(&mut active, next, end), Pose::open(next));
        assert!(active.is_none());
    }

    #[test]
    fn a_partial_restore_only_allocates_pixels_that_can_be_displayed() {
        let client = Area::new((0, 0).into(), (3840, 2160).into());
        let half = Area::new((0, 0).into(), (1920, 1080).into());
        let thin = Area::new((0, 0).into(), (480, 540).into());
        let target = Area::new((0, 0).into(), (1440, 180).into());
        for scale in [1., 1.25, 1.5, 2.] {
            assert_eq!(snapshot_scale(scale, client, client, None), scale);
            assert_eq!(snapshot_scale(scale, client, half, None), scale * 0.5);
            assert_eq!(snapshot_scale(scale, client, thin, None), scale * 0.25);
            assert_eq!(
                snapshot_scale(scale, client, thin, Some(target)),
                scale * 0.375
            );
            assert_eq!(snapshot_scale(scale, thin, client, None), scale);
        }
    }

    #[test]
    fn closing_mirrors_opening_and_keeps_the_shadow_on_the_previous_output() {
        let client = Area::new((8, 12).into(), (800, 600).into());
        let bbox = Area::new((-4, -4).into(), (824, 632).into());
        let left = Area::new((-1440, 0).into(), (1440, 900).into());
        let open = Pose::open(Area::new((4, 120).into(), client.size));
        assert!(!open.rect.overlaps(left));
        assert!(open.bounds(client, bbox).overlaps(left));
        for i in 0..=240 {
            let t = f64::from(i) / 240.;
            let closed = open.leaving(None, t);
            assert_eq!(closed, open.entering(Look::appearing(1. - t)));
            assert!(closed.rect.loc.y >= open.rect.loc.y);
        }
        assert_eq!(open.leaving(None, 1.).opacity, 0.);
    }

    #[test]
    fn fold_aims_at_the_dock_on_the_windows_own_monitor() {
        let screen = Rectangle::new((-1440, 100).into(), (1440, 900).into());
        let at = Rectangle::new((-1200, 200).into(), (800, 600).into());
        let target = dock_target(screen, at);
        assert_eq!(target, Rectangle::new((-760, 932).into(), (80, 60).into()));
        assert_eq!(between(at, target, 0.0), at);
        assert_eq!(between(target, at, 1.0), at);
    }

    #[test]
    fn folding_follows_the_real_dock_and_falls_back_when_detached() {
        let screen = Area::new((-1440, 100).into(), (1440, 900).into());
        let client = Area::new((-1200, 200).into(), (800, 600).into());
        let dock = Area::new((120, 790).into(), (500, 90).into());
        let target = fold_target(screen, Some(dock), client);
        assert_eq!(target, Area::new((-1110, 905).into(), (80, 60).into()));
        let gone = Area::new((120, 900).into(), dock.size);
        for body in [Some(gone), None] {
            assert_eq!(
                fold_target(screen, body, client),
                dock_target(screen, client)
            );
        }
    }

    #[test]
    fn every_reversal_starts_with_the_same_client_and_opacity() {
        let open = Pose::open(Area::new((-1251, 120).into(), (883, 613).into()));
        let dock = Area::new((-720, 980).into(), (88, 61).into());
        let start = Instant::now();
        let restore = |from| Morph {
            from,
            restoring: true,
            since: Some(start),
            requested: start,
        };
        let mut last = open;
        for i in 0..=240 {
            let t = f64::from(i) / 240.0;
            let shown = open.leaving(Some(dock), t);
            assert!(shown.rect.loc.y >= last.rect.loc.y);
            assert!(shown.rect.size.w <= last.rect.size.w);
            assert!(shown.opacity <= last.opacity);
            assert_eq!(restore(shown).sample(open.rect, 0.0), shown);
            let back = restore(shown).sample(open.rect, 0.36);
            assert_eq!(back.leaving(Some(dock), 0.0), back);
            assert_eq!(back.leaving(None, 0.0), back);
            assert_eq!(restore(back).sample(open.rect, 1.0), open);
            last = shown;
        }
        assert_eq!(last, Pose::hidden(dock));
        let mid = open.leaving(Some(dock), 0.5);
        assert!(mid.rect.loc.y < between(open.rect, dock, 0.5).loc.y);
        assert_eq!(mid, restore(last).sample(open.rect, 0.5));
    }

    #[test]
    fn shadows_scale_around_the_client_instead_of_resizing_it() {
        let client = Area::new((10, 8).into(), (800, 600).into());
        let bbox = Area::new((-6, -12).into(), (832, 650).into());
        let half = Area::new((-500, 32).into(), (400, 300).into());
        assert_eq!(picture_bounds(client, bbox, client), bbox);
        assert_eq!(
            picture_bounds(client, bbox, half),
            Area::new((-508, 22).into(), (416, 325).into())
        );
        assert_eq!(picture_bounds(client, client, half), half);
    }

    #[test]
    fn redirecting_a_restore_to_a_snap_keeps_the_partial_opacity() {
        let from = Pose::open(Area::new((40, 100).into(), (640, 480).into()))
            .scaled(Look::appearing(0.35));
        let target = Area::new((0, 32).into(), (960, 1048).into());
        let resize = Morph {
            from,
            restoring: false,
            requested: Instant::now(),
            since: None,
        };
        assert_eq!(resize.sample(target, 0.0), from);
        assert_eq!(resize.sample(target, 1.0), Pose::open(target));
        assert_eq!(
            resize.sample(target, 0.5).rect,
            between(from.rect, target, 0.5)
        );
    }
}
