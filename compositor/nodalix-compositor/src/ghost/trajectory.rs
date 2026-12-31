// SPDX-License-Identifier: GPL-3.0-or-later
//! Window placement and opacity independent of the renderer and surface lifetime.
use std::time::Instant;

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

    /// The horizontal motion leads the descent slightly. Fade near the dock,
    /// preserving both endpoints even when either is already partly visible.
    fn toward_dock(self, dock: Self, t: f64) -> Self {
        let mut rect = between(self.rect, dock.rect, t);
        let dy = f64::from(dock.rect.loc.y - self.rect.loc.y);
        rect.loc.y = self.rect.loc.y + (dy * t * (0.72 + 0.28 * t)).round() as i32;
        let fade = (t * t) as f32;
        Self {
            rect,
            opacity: self.opacity * (1.0 - fade) + dock.opacity * fade,
        }
    }

    pub(super) fn leaving(self, target: Option<Area>, done: f64) -> Self {
        match target {
            Some(target) => self.toward_dock(Self::hidden(target), done),
            None => self.scaled(anim::leaving(done)),
        }
    }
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
