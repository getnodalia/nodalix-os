// SPDX-License-Identifier: GPL-3.0-or-later
//! One bounded set of slots. Keep it still between pages, even on a short last page.

use super::{
    Area, CELL, GAP, Logical, NAME, NARROWEST, PAD, Point, Press, ROOM, THUMB, WIDEST, arrange,
    step,
};

const HEIGHT: f64 = THUMB + NAME + CELL * 3.0;
const FOOT: f64 = NAME + GAP;
const MAX_COLUMNS: usize = 6;
const MAX_ROWS: usize = 4;

pub(super) struct Layout {
    pub screen: Area,
    pub card: Area,
    pub places: Vec<Area>,
    pub footer: Area,
    columns: usize,
    count: usize,
}

impl Layout {
    /// Geometry is in logical desktop coordinates, including negative origins.
    /// Read source dimensions only for the compact, single-row presentation.
    pub fn new(screen: Area, count: usize, shape: impl Fn(usize) -> f64) -> Option<Self> {
        let w = (screen.size.w * ROOM).floor();
        let h = (screen.size.h * ROOM).floor();
        if count == 0 || !w.is_finite() || !h.is_finite() || w < 96.0 || h < 112.0 {
            return None;
        }
        let inner = w - 2.0 * PAD;
        // Keep the workspace hint and the counter in a single non-interactive row.
        let free = h - 2.0 * PAD - FOOT;
        let number = |room: f64, length: f64| ((room + GAP) / (length + GAP)).floor() as usize;
        let centered = |width: f64, height: f64| {
            let x = screen.loc.x + ((screen.size.w - width) / 2.0).round();
            let y = screen.loc.y + ((screen.size.h - height) / 2.0).round();
            Area::new((x, y).into(), (width, height).into())
        };
        let footer = |card: Area| {
            Area::new(
                (card.loc.x + PAD, card.loc.y + card.size.h - PAD - NAME).into(),
                (card.size.w - 2.0 * PAD, NAME).into(),
            )
        };
        if free >= HEIGHT && count <= number(inner, NARROWEST + CELL * 2.0).min(MAX_COLUMNS) {
            let shapes: Vec<_> = (0..count).map(shape).collect();
            let (mut places, (width, height)) = arrange(&shapes, w);
            if height <= HEIGHT + PAD * 2.0 && width <= w {
                let card = centered(width, height + FOOT);
                for place in &mut places {
                    place.loc += card.loc;
                }
                return Some(Self {
                    screen,
                    card,
                    places,
                    footer: footer(card),
                    columns: count,
                    count,
                });
            }
        }
        let columns = number(inner, 200.0).clamp(1, MAX_COLUMNS).min(count);
        let needed = count.div_ceil(columns);
        let rows = number(free, HEIGHT).clamp(1, MAX_ROWS).min(needed);
        let extent =
            |space: f64, n: usize, limit: f64| ((space + GAP) / n as f64 - GAP).floor().min(limit);
        let width = extent(inner, columns, WIDEST + 2.0 * CELL);
        let height = extent(free, rows, HEIGHT);
        let length = |n: usize, slot: f64| n as f64 * (slot + GAP) - GAP + 2.0 * PAD;
        let card = centered(length(columns, width), length(rows, height) + FOOT);
        let places = (0..(columns * rows).min(count))
            .map(|slot| {
                let row = slot / columns;
                let col = slot % columns;
                let x = card.loc.x + PAD + col as f64 * (width + GAP);
                let y = card.loc.y + PAD + row as f64 * (height + GAP);
                Area::new((x, y).into(), (width, height).into())
            })
            .collect();
        Some(Self {
            screen,
            card,
            places,
            footer: footer(card),
            columns,
            count,
        })
    }

    /// Only add the counter when there is more than one page.
    pub fn position(&self, selected: usize) -> Option<(usize, usize)> {
        (self.places.len() < self.count).then_some((selected + 1, self.count))
    }

    pub fn start(&self, selected: usize) -> usize {
        selected / self.places.len() * self.places.len()
    }

    pub fn hit(&self, selected: usize, at: Point<f64, Logical>) -> Option<usize> {
        let slot = self.places.iter().position(|place| place.contains(at))?;
        let index = self.start(selected) + slot;
        (index < self.count).then_some(index)
    }

    pub fn navigate(&self, selected: usize, press: Press) -> usize {
        let last = self.count - 1;
        let page = self.places.len();
        match press {
            Press::First => 0,
            Press::Last => last,
            Press::PageUp => selected.saturating_sub(page),
            Press::PageDown => selected.saturating_add(page).min(last),
            Press::Up | Press::Down if self.count <= self.columns => {
                step(selected, self.count, press == Press::Down)
            }
            Press::Up if selected < self.columns => {
                (last / self.columns * self.columns + selected).min(last)
            }
            Press::Up => selected - self.columns,
            Press::Down if selected / self.columns == last / self.columns => {
                selected % self.columns
            }
            Press::Down => selected.saturating_add(self.columns).min(last),
            Press::Next => step(selected, self.count, true),
            Press::Previous => step(selected, self.count, false),
            _ => selected,
        }
    }
}

/// A high-resolution wheel can deliver a notch in many parts. A finger stop,
/// a reversal or new input device must not inherit another gesture's remainder.
#[derive(Debug, Default)]
pub(crate) struct Wheel {
    remainder: f64,
    discrete: bool,
}

impl Wheel {
    pub fn advance(&mut self, ticks: Option<f64>, pixels: Option<f64>) -> isize {
        let discrete = ticks.is_some_and(|v| v != 0.0);
        let (delta, unit) = if discrete {
            (ticks.unwrap_or_default(), 120.0)
        } else {
            (pixels.unwrap_or_default(), 48.0)
        };
        if !delta.is_finite() || delta == 0.0 {
            self.remainder = 0.0;
            return 0;
        }
        if self.discrete != discrete || self.remainder * delta < 0.0 {
            self.remainder = 0.0;
        }
        self.discrete = discrete;
        self.remainder += delta.clamp(-8.0 * unit, 8.0 * unit);
        let steps = (self.remainder / unit).trunc();
        self.remainder -= steps * unit;
        steps as isize
    }
}

/// Keep the same window when an earlier client disappears. If the selected
/// client goes away, prefer its successor, then its predecessor.
pub(super) fn after_removal(selected: usize, removed: usize, remaining: usize) -> usize {
    selected
        .saturating_sub(usize::from(removed < selected))
        .min(remaining.saturating_sub(1))
}

#[cfg(test)]
mod tests {
    use super::super::{Keysym, thumbnail};
    use super::*;

    fn screen(w: f64, h: f64) -> Area {
        Area::new((-1919.0, -315.0).into(), (w, h).into())
    }

    #[test]
    fn all_pages_fit_even_on_a_small_or_portrait_output() {
        for (w, h) in [
            (128.0, 136.0),
            (320.0, 240.0),
            (375.0, 812.0),
            (800.0, 480.0),
            (1366.0, 768.0),
            (1920.0, 1080.0),
            (7680.0, 4320.0),
        ] {
            let screen = screen(w, h);
            for count in [1, 2, 5, 6, 12, 24, 25, 57, 300] {
                let layout = Layout::new(screen, count, |i| [0.2, 1.77, 5.0][i % 3]).unwrap();
                assert_eq!(layout.screen, screen);
                assert!(screen.contains_rect(layout.card));
                assert_eq!(layout.position(0).is_some(), layout.places.len() < count);
                let footer = layout.footer;
                assert!(layout.card.contains_rect(footer));
                assert_eq!(layout.hit(0, footer.loc), None);
                for (i, &place) in layout.places.iter().enumerate() {
                    assert!(layout.card.contains_rect(place));
                    assert!(!layout.places[..i].iter().any(|a| a.overlaps(place)));
                    assert!(!place.overlaps(footer));
                    assert!(place.loc.y + place.size.h + GAP <= footer.loc.y);
                    for size in [(1920.0, 1080.0), (800.0, 1800.0), (60.0, 20.0)] {
                        let small = thumbnail(place, size);
                        assert!(small.size.w > 0.0 && small.size.h > 0.0);
                        assert!(place.contains_rect(small));
                        assert!(
                            small.loc.y + small.size.h <= place.loc.y + place.size.h - CELL - NAME
                        );
                        assert!((small.size.w / small.size.h - size.0 / size.1).abs() < 1e-8);
                    }
                }
                for selected in 0..count {
                    let slot = selected - layout.start(selected);
                    assert_eq!(
                        layout.hit(selected, layout.places[slot].loc),
                        Some(selected)
                    );
                    assert!(layout.hit(selected, layout.card.loc).is_none());
                }
            }
        }
    }

    #[test]
    fn a_page_has_bounded_work_and_no_phantom_window_on_the_last_row() {
        let layout = Layout::new(screen(7680.0, 4320.0), 100_001, |_| {
            panic!("large lists need no geometry queries")
        })
        .unwrap();
        assert_eq!(layout.places.len(), 24);
        assert_eq!(layout.start(100_000), 99_984);
        assert_eq!(layout.hit(100_000, layout.places[16].loc), Some(100_000));
        assert_eq!(layout.hit(100_000, layout.places[17].loc), None);
        assert!(Layout::new(screen(0.0, 0.0), 1, |_| 1.0).is_none());
        assert!(Layout::new(screen(800.0, 600.0), 0, |_| 1.0).is_none());
    }

    #[test]
    fn columns_and_pages_follow_the_selected_window() {
        let layout = Layout::new(screen(1280.0, 800.0), 32, |_| 1.0).unwrap();
        assert_eq!(layout.columns, 5);
        assert_eq!(layout.places.len(), 15);
        for (from, key, to) in [
            (0, Keysym::End, 31),
            (31, Keysym::Home, 0),
            (2, Keysym::Down, 7),
            (17, Keysym::Up, 12),
            (30, Keysym::Down, 0),
            (4, Keysym::Up, 31),
            (29, Keysym::Down, 31),
            (19, Keysym::Page_Up, 4),
            (1, Keysym::Page_Down, 16),
            (21, Keysym::Page_Down, 31),
            (31, Keysym::Tab, 0),
        ] {
            assert_eq!(layout.navigate(from, Press::of(key, false).unwrap()), to);
        }
        let one = Layout::new(screen(1920.0, 1080.0), 3, |_| 1.4).unwrap();
        assert_eq!(one.navigate(0, Press::Up), 2);
        assert_eq!(one.navigate(2, Press::Down), 0);
    }

    #[test]
    fn a_smooth_wheel_accumulates_until_a_detent_and_resets_on_stop() {
        let mut wheel = Wheel::default();
        for _ in 0..119 {
            assert_eq!(wheel.advance(Some(1.0), Some(2.0)), 0);
        }
        assert_eq!(wheel.advance(Some(1.0), Some(2.0)), 1);
        assert_eq!(wheel.advance(Some(-240.0), None), -2);
        assert_eq!(wheel.advance(Some(80.0), None), 0);
        assert_eq!(wheel.advance(None, Some(40.0)), 0);
        assert_eq!(wheel.advance(None, None), 0);
        assert_eq!(wheel.advance(None, Some(12.0)), 0);
        assert_eq!(wheel.advance(None, Some(-36.0)), 0);
        assert_eq!(wheel.advance(None, Some(-12.0)), -1);
        assert_eq!(wheel.advance(None, Some(f64::NAN)), 0);
        assert_eq!(wheel.advance(None, Some(1e20)), 8);
    }

    #[test]
    fn losing_another_window_keeps_the_same_choice() {
        assert_eq!(after_removal(7, 3, 9), 6);
        assert_eq!(after_removal(7, 7, 9), 7);
        assert_eq!(after_removal(7, 8, 9), 7);
        assert_eq!(after_removal(9, 9, 9), 8);
        assert_eq!(after_removal(0, 0, 0), 0);
    }
}
