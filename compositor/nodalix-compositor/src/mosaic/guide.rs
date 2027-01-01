// SPDX-License-Identifier: GPL-3.0-or-later
//! The strip of window layouts reached by dragging to the top edge.
//! It owns no client images, timers or surfaces. All coordinates are logical.

use std::time::Instant;

use nodalia_theme::{Rgba, motion};
use smithay::utils::{Logical, Rectangle};

use crate::{
    anim,
    geometry::{self, Area, Snap},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Limits {
    pub min: (i32, i32),
    pub max: (i32, i32),
}

impl Limits {
    pub fn fixed(self) -> bool {
        self.min.0 > 0 && self.min.1 > 0 && self.min == self.max
    }

    pub fn fits(self, area: Area) -> bool {
        let allows = |n, min, max| n > 0 && n >= min && (max <= 0 || n <= max);
        !self.fixed()
            && allows(area.width, self.min.0, self.max.0)
            && allows(area.height, self.min.1, self.max.1)
    }
}

const DESIGNS: [&[Snap]; 6] = [
    &[Snap::Maximized],
    &[Snap::Left, Snap::Right],
    &[Snap::LeftWide, Snap::RightThird],
    &[Snap::LeftThird, Snap::RightWide],
    &[Snap::LeftThird, Snap::MiddleThird, Snap::RightThird],
    &[
        Snap::TopLeft,
        Snap::TopRight,
        Snap::BottomLeft,
        Snap::BottomRight,
    ],
];

fn label(snap: Snap) -> &'static str {
    match snap {
        Snap::Maximized => "Maximizar",
        Snap::Left => "Mitad izquierda",
        Snap::Right => "Mitad derecha",
        Snap::LeftThird => "Tercio izquierdo",
        Snap::MiddleThird => "Tercio central",
        Snap::RightThird => "Tercio derecho",
        Snap::LeftWide => "Dos tercios a la izquierda",
        Snap::RightWide => "Dos tercios a la derecha",
        Snap::TopLeft => "Arriba a la izquierda",
        Snap::TopRight => "Arriba a la derecha",
        Snap::BottomLeft => "Abajo a la izquierda",
        Snap::BottomRight => "Abajo a la derecha",
    }
}

fn inside(area: Area, (x, y): (i32, i32)) -> bool {
    x >= area.x && x < area.x + area.width && y >= area.y && y < area.y + area.height
}

fn pad(area: Area, by: i32) -> Area {
    Area {
        x: area.x - by,
        y: area.y - by,
        width: area.width + 2 * by,
        height: area.height + 2 * by,
    }
}

#[derive(Debug)]
struct Tile {
    body: Area,
    snap: Snap,
    enabled: bool,
}

#[derive(Debug)]
pub struct Guide {
    pub usable: Area,
    pub limits: Limits,
    pub since: Option<Instant>,
    panel: Area,
    tiles: Vec<Tile>,
    hover: Option<usize>,
}

impl Guide {
    /// Build once on entry, with two rows on narrow outputs. On very small
    /// outputs keep the ordinary edge gestures instead of obscuring the window.
    pub fn new(usable: Area, limits: Limits) -> Option<Self> {
        if usable.width < 294 || usable.height < 212 || limits.fixed() {
            return None;
        }
        let cols = if usable.width >= 590 { 6 } else { 3 };
        let w = ((usable.width - 64 + 14) / cols - 14).min(96);
        let h = w * 5 / 8;
        let width = cols * (w + 14) - 14 + 32;
        let height = (6 / cols) * (h + 12) + 32;
        let panel = Area {
            x: usable.x + (usable.width - width) / 2,
            y: usable.y + 14,
            width,
            height,
        };
        let mut tiles = Vec::with_capacity(14);
        for (index, design) in DESIGNS.iter().enumerate() {
            let i = index as i32;
            let x = panel.x + 16 + (i % cols) * (w + 14);
            let y = panel.y + 14 + (i / cols) * (h + 12);
            // Use the very same partition as the eventual drop. Three to one
            // keeps the gutters around three points, even for thirds.
            let miniature = Area {
                x: -8,
                y: -8,
                width: w * 3 + 16,
                height: h * 3 + 16,
            };
            for &snap in *design {
                let body = if snap == Snap::Maximized {
                    Area {
                        x,
                        y,
                        width: w,
                        height: h,
                    }
                } else {
                    let p = geometry::snapped(miniature, snap);
                    Area {
                        x: x + p.x / 3,
                        y: y + p.y / 3,
                        width: (p.x + p.width) / 3 - p.x / 3,
                        height: (p.y + p.height) / 3 - p.y / 3,
                    }
                };
                tiles.push(Tile {
                    body,
                    snap,
                    enabled: limits.fits(geometry::snapped(usable, snap)),
                });
            }
        }
        tiles.iter().any(|tile| tile.enabled).then_some(Self {
            usable,
            limits,
            since: None,
            panel,
            tiles,
            hover: None,
        })
    }

    /// The top edge remains a quick maximise gesture. A corridor connects
    /// the edge to the palette so that the pointer can reach the lower row.
    pub fn retains(&self, (x, y): (i32, i32)) -> bool {
        let p = pad(self.panel, 8);
        x >= p.x && x < p.x + p.width && y < p.y + p.height
    }

    /// The same hit test drives both preview and release. A gap or a disabled
    /// zone must never inherit the previous tile's destination.
    pub fn aim(&mut self, at: (i32, i32), edge: Option<Snap>) -> Option<Snap> {
        self.hover = if edge == Some(Snap::Maximized) {
            Some(0)
        } else {
            self.tiles
                .iter()
                .position(|tile| inside(pad(tile.body, 1), at))
        };
        let tile = self.tiles.get(self.hover?)?;
        tile.enabled.then_some(tile.snap)
    }

    /// Emit front to back. Opacity and position animate independently of
    /// rasterisation, so the compositor's small card cache can reuse every tile.
    pub fn paint(
        &self,
        now: Instant,
        accent: Rgba,
        mut draw: impl FnMut(Area, i32, Rgba, f64, Option<&'static str>),
    ) {
        let (shown, offset) = anim::sheet(self.since, now, false);
        if shown <= 0.0 {
            return;
        }
        let mut item = |mut area: Area, radius, color, alpha, name| {
            area.y += offset;
            draw(area, radius, color, f64::from(shown) * alpha, name);
        };
        let white = Rgba {
            r: 255,
            g: 255,
            b: 255,
            a: 255,
        };
        let panel = Rgba {
            r: 26,
            g: 30,
            b: 39,
            a: 255,
        };
        let text = match self.hover.and_then(|i| self.tiles.get(i)) {
            Some(tile) if tile.enabled => label(tile.snap),
            Some(_) => "La ventana no cabe aquí",
            None => "Elige una zona",
        };
        let p = self.panel;
        let title = Area {
            x: p.x + 12,
            y: p.y + p.height - 29,
            width: p.width - 24,
            height: 20,
        };
        item(title, 0, white, 0.95, Some(text));
        for (i, tile) in self.tiles.iter().enumerate() {
            let active = Some(i) == self.hover && tile.enabled;
            if active {
                item(tile.body, 5, accent, 1.0, None);
                item(pad(tile.body, 1), 6, white, 0.85, None);
            } else {
                item(
                    tile.body,
                    5,
                    white,
                    if tile.enabled { 0.28 } else { 0.08 },
                    None,
                );
            }
        }
        item(p, 20, panel, 0.96, None);
        item(pad(p, 1), 21, white, 0.23, None);
        item(
            Area {
                y: p.y + 3,
                ..pad(p, 2)
            },
            22,
            Rgba {
                r: 0,
                g: 0,
                b: 0,
                a: 255,
            },
            0.18,
            None,
        );
    }
}

/// Only a drag that has actually touched the top edge can select a layout.
/// A normal drag across the same strip never opens or commits a tile.
#[derive(Debug, Default)]
pub struct Picker {
    pub guide: Option<Guide>,
    cancelled: bool,
}

impl Picker {
    pub fn cancel(&mut self) {
        self.guide = None;
        self.cancelled = true;
    }

    pub fn target(
        &mut self,
        screen: Area,
        usable: Area,
        at: (i32, i32),
        limits: impl FnOnce() -> Limits,
        begin: impl FnOnce() -> Option<Instant>,
    ) -> Option<Snap> {
        if self.cancelled {
            return None;
        }
        let edge = geometry::edge(screen, usable, at);
        let top = edge == Some(Snap::Maximized);
        self.guide = self
            .guide
            .take()
            .filter(|g| g.usable == usable && (top || g.retains(at)));
        if edge.is_none() && self.guide.is_none() {
            return None;
        }
        let bounds = limits();
        let entering = self.guide.is_none() && top;
        if entering || self.guide.as_ref().is_some_and(|g| g.limits != bounds) {
            self.guide = Guide::new(usable, bounds);
            if entering && let Some(guide) = &mut self.guide {
                guide.since = begin();
            }
        }
        if let Some(guide) = &mut self.guide {
            guide.aim(at, edge)
        } else {
            edge.filter(|&snap| bounds.fits(geometry::snapped(usable, snap)))
        }
    }
}

/// Keep the outline moving through the small gaps between designs. Fading
/// an old rectangle never makes it a drop target. A quick reversal starts at
/// both its displayed position and opacity. No reference to a client is held.
#[derive(Clone, Copy, Debug)]
pub struct Preview {
    pub hint: anim::Hint,
    pub since: Option<Instant>,
    from: f64,
    visible: bool,
}

impl Preview {
    pub fn opacity(self, now: Instant) -> f64 {
        let t = self
            .since
            .and_then(|start| anim::progress(start, now, motion::STATE))
            .unwrap_or(1.0);
        self.opacity_at(t)
    }

    pub fn opacity_at(self, t: f64) -> f64 {
        let end = if self.visible { 1.0 } else { 0.0 };
        self.from + (end - self.from) * t
    }

    pub fn follow(
        current: &mut Option<Self>,
        target: Option<Rectangle<i32, Logical>>,
        begin: impl FnOnce() -> Option<Instant>,
    ) {
        let Some(old) = *current else {
            // The palette can open without a highlight, e.g. when a
            // maximum width forbids maximising but permits a third.
            *current = Some(Self {
                hint: anim::Hint::new(target.unwrap_or_default()),
                since: target.and_then(|_| begin()),
                from: 0.0,
                visible: target.is_some(),
            });
            return;
        };
        let visible = target.is_some();
        if old.visible == visible && target.is_none_or(|r| r == old.hint.target) {
            return;
        }
        let start = begin();
        let opacity = start.map_or(0.0, |time| old.opacity(time));
        let hint = match target {
            Some(rect) if opacity == 0.0 => anim::Hint::new(rect),
            Some(rect) => old.hint.redirect(rect, start),
            None => old.hint,
        };
        *current = Some(if old.visible == visible {
            Self { hint, ..old }
        } else {
            Self {
                hint,
                visible,
                since: start,
                from: opacity,
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const SCREEN: Area = Area {
        x: -1280,
        y: -225,
        width: 1280,
        height: 800,
    };
    const USABLE: Area = Area {
        y: -193,
        height: 680,
        ..SCREEN
    };
    const TOP: (i32, i32) = (-640, -225);
    const MONITOR: Limits = Limits {
        min: (800, 400),
        max: (0, 0),
    };

    fn center(r: Area) -> (i32, i32) {
        (r.x + r.width / 2, r.y + r.height / 2)
    }

    fn tile(guide: &Guide, snap: Snap) -> (i32, i32) {
        center(guide.tiles.iter().find(|t| t.snap == snap).unwrap().body)
    }

    fn act(picker: &mut Picker, at: (i32, i32), limits: Limits) -> Option<Snap> {
        picker.target(SCREEN, USABLE, at, || limits, || None)
    }

    #[test]
    fn all_visible_tiles_match_their_drop_on_offset_and_portrait_displays() {
        for width in [294, 360, 589, 590, 768, 1365, 1920, 3440] {
            let usable = Area {
                width,
                height: 212,
                ..USABLE
            };
            let mut guide = Guide::new(usable, Limits::default()).unwrap();
            assert_eq!(guide.tiles.len(), 14);
            assert!(inside(usable, (guide.panel.x, guide.panel.y)));
            assert!(inside(
                usable,
                (
                    guide.panel.x + guide.panel.width - 1,
                    guide.panel.y + guide.panel.height - 1
                )
            ));
            for index in 0..guide.tiles.len() {
                let body = guide.tiles[index].body;
                assert!(body.width >= 18 && body.height >= 18);
                for at in [
                    (body.x, body.y),
                    center(body),
                    (body.x + body.width - 1, body.y + body.height - 1),
                ] {
                    assert!(inside(guide.panel, at) && guide.retains(at));
                    assert_eq!(guide.aim(at, None), Some(guide.tiles[index].snap));
                    assert_eq!(guide.hover, Some(index));
                }
            }
        }
        assert!(
            Guide::new(
                Area {
                    width: 280,
                    ..USABLE
                },
                Limits::default()
            )
            .is_none()
        );
        assert!(
            Guide::new(
                Area {
                    height: 208,
                    ..USABLE
                },
                Limits::default()
            )
            .is_none()
        );
    }

    #[test]
    fn crossing_the_strip_without_touching_the_top_does_no_layout_work() {
        let mut picker = Picker::default();
        for x in -1200..-80 {
            assert_eq!(
                picker.target(
                    SCREEN,
                    USABLE,
                    (x, -145),
                    || panic!("ordinary drags don't query size hints"),
                    || panic!("ordinary drags don't schedule animation")
                ),
                None
            );
        }
        assert!(picker.guide.is_none());
        assert_eq!(
            act(&mut picker, (-1280, 70), Limits::default()),
            Some(Snap::Left)
        );
        assert_eq!(
            act(&mut picker, (-1, 481), Limits::default()),
            Some(Snap::BottomRight)
        );
        assert!(picker.guide.is_none());
    }

    #[test]
    fn one_entry_can_retarget_without_restarting_or_rebuilding_the_strip() {
        let mut picker = Picker::default();
        let now = Instant::now();
        assert_eq!(
            picker.target(SCREEN, USABLE, TOP, Limits::default, || Some(now)),
            Some(Snap::Maximized)
        );
        let guide = picker.guide.as_ref().unwrap();
        let storage = guide.tiles.as_ptr();
        let first = tile(guide, Snap::LeftWide);
        let last = tile(guide, Snap::RightThird);
        let gap = (guide.panel.x + 3, first.1);
        for (at, expected) in [
            (first, Some(Snap::LeftWide)),
            (gap, None),
            (last, Some(Snap::RightThird)),
            (last, Some(Snap::RightThird)),
            (TOP, Some(Snap::Maximized)),
        ] {
            assert_eq!(
                picker.target(SCREEN, USABLE, at, Limits::default, || panic!(
                    "already open"
                )),
                expected
            );
            let visible = picker.guide.as_ref().unwrap();
            assert_eq!(visible.since, Some(now));
            assert_eq!(visible.tiles.as_ptr(), storage);
        }
        assert_eq!(act(&mut picker, center(USABLE), Limits::default()), None);
        assert!(picker.guide.is_none());
        assert_eq!(act(&mut picker, first, Limits::default()), None);
    }

    #[test]
    fn disabled_tiles_and_changed_client_bounds_cannot_commit_a_stale_target() {
        let mut picker = Picker::default();
        assert_eq!(act(&mut picker, TOP, MONITOR), Some(Snap::Maximized));
        let guide = picker.guide.as_ref().unwrap();
        let wide = tile(guide, Snap::LeftWide);
        let third = tile(guide, Snap::RightThird);
        assert_eq!(act(&mut picker, wide, MONITOR), Some(Snap::LeftWide));
        assert_eq!(act(&mut picker, third, MONITOR), None);
        let small = Limits {
            min: (240, 200),
            max: (450, 0),
        };
        assert_eq!(act(&mut picker, third, small), Some(Snap::RightThird));
        assert_eq!(act(&mut picker, wide, small), None);
        assert_eq!(act(&mut picker, TOP, small), None);
        assert!(picker.guide.is_some());
        let fixed = Limits {
            min: (416, 664),
            max: (416, 664),
        };
        assert_eq!(act(&mut picker, third, fixed), None);
        assert!(picker.guide.is_none());
        assert_eq!(act(&mut picker, TOP, fixed), None);
        assert!(picker.guide.is_none());
    }

    #[test]
    fn escape_suppresses_edges_until_release_and_a_new_output_needs_its_own_entry() {
        let mut picker = Picker::default();
        act(&mut picker, TOP, MONITOR);
        picker.cancel();
        assert_eq!(act(&mut picker, TOP, MONITOR), None);
        assert_eq!(act(&mut picker, (-1, 200), Limits::default()), None);
        assert!(picker.guide.is_none());
        picker = Picker::default();
        assert_eq!(act(&mut picker, TOP, MONITOR), Some(Snap::Maximized));
        let other = Area { x: 0, ..SCREEN };
        let usable = Area { x: 0, ..USABLE };
        assert_eq!(
            picker.target(other, usable, (640, -145), Limits::default, || None),
            None
        );
        assert!(picker.guide.is_none());
        assert_eq!(
            picker.target(other, usable, (640, -224), Limits::default, || None),
            Some(Snap::Maximized)
        );
        assert_eq!(picker.guide.unwrap().usable, usable);
    }

    #[test]
    fn motion_disabled_draws_the_final_frame_and_keeps_the_accent_on_one_tile() {
        let mut guide = Guide::new(USABLE, MONITOR).unwrap();
        let at = tile(&guide, Snap::LeftWide);
        guide.aim(at, None);
        let ink = Rgba {
            r: 255,
            g: 151,
            b: 42,
            a: 255,
        };
        let now = Instant::now();
        let sample = |g: &Guide, time| {
            let mut parts = Vec::new();
            g.paint(time, ink, |area, radius, color, alpha, name| {
                parts.push((
                    area,
                    radius,
                    [color.r, color.g, color.b, color.a],
                    alpha,
                    name,
                ));
            });
            parts
        };
        let ready = sample(&guide, now);
        assert_eq!(
            ready.iter().filter(|p| p.2 == [255, 151, 42, 255]).count(),
            1
        );
        assert_eq!(ready[0].4, Some("Dos tercios a la izquierda"));
        guide.since = Some(now);
        assert!(sample(&guide, now).is_empty());
        assert_eq!(sample(&guide, now + Duration::from_secs(1)), ready);
    }

    #[test]
    fn crossing_gaps_reverses_the_hint_without_jumps_or_idle_animation() {
        let a = Rectangle::new((8, 40).into(), (840, 664).into());
        let b = Rectangle::new((856, 40).into(), (416, 664).into());
        let now = Instant::now();
        let mut current = None;
        Preview::follow(&mut current, Some(a), || None);
        assert_eq!(current.unwrap().opacity(now), 1.0);
        Preview::follow(&mut current, Some(a), || panic!("already there"));
        Preview::follow(&mut current, None, || Some(now));
        Preview::follow(&mut current, None, || panic!("already fading"));
        let next = now + Duration::from_millis(12);
        let during = current.unwrap().opacity(next);
        assert!(during > 0.0 && during < 1.0);
        Preview::follow(&mut current, Some(b), || Some(next));
        let new = current.unwrap();
        assert_eq!(new.opacity(next), during);
        assert_eq!(new.hint.at(next), a);
        assert_eq!(new.hint.at(next + Duration::from_secs(1)), b);
        assert_eq!(new.opacity(next + Duration::from_secs(1)), 1.0);
        Preview::follow(&mut current, None, || None);
        assert_eq!(current.unwrap().opacity(next), 0.0);
    }
}
