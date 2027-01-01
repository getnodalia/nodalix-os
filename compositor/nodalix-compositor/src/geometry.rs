// SPDX-License-Identifier: GPL-3.0-or-later
//! Where windows go. Plain arithmetic, kept apart from the compositor so it can be tested.

use smithay::utils::{Logical, Physical, Point, Rectangle, Size};

/// A rectangle in logical pixels: the unit windows are placed in, whatever the screen's scale.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// The display-local sampling bounds for a floating surface. Neighbouring
/// windows contribute up to 48 points beyond the edge. Never sample another output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Backdrop {
    pub body: Rectangle<i32, Logical>,
    pub input: Rectangle<i32, Logical>,
    pub radius: i32,
}

impl Backdrop {
    pub fn new(
        body: Rectangle<i32, Logical>,
        screen: Size<i32, Logical>,
        radius: i32,
    ) -> Option<Self> {
        let bounds = Rectangle::from_size(screen);
        let body = body.intersection(bounds)?;
        if body.size.is_empty() {
            return None;
        }
        let left = (body.loc.x - 52).max(0);
        let top = (body.loc.y - 52).max(0);
        let right = (body.loc.x + body.size.w).saturating_add(52).min(screen.w);
        let bottom = (body.loc.y + body.size.h).saturating_add(52).min(screen.h);
        let input = Rectangle::new((left, top).into(), (right - left, bottom - top).into());
        Some(Self {
            body,
            input,
            radius,
        })
    }

    /// Keep a single patch of the desktop under the entire vertical slide.
    /// Only the mask moves. Even the last frame uses the same sampling grid.
    pub fn sliding(
        body: Rectangle<i32, Logical>,
        screen: Size<i32, Logical>,
        radius: i32,
        offset: i32,
        travel: i32,
    ) -> Option<Self> {
        let visible = body.intersection(Rectangle::from_size(screen))?;
        if visible.size.is_empty() {
            return None;
        }
        let mut rest = body;
        rest.loc.y -= offset;
        let mut other = rest;
        other.loc.y += travel;
        let mut backdrop = Self::new(rest.merge(other), screen, radius)?;
        backdrop.body = visible;
        Some(backdrop)
    }

    /// Quarter resolution in logical points, bounded even on very large displays.
    pub fn working_size(size: Size<i32, Logical>) -> Size<i32, Physical> {
        let side = |n: i32| (n.saturating_add(3) / 4).clamp(1, 1024);
        (side(size.w), side(size.h)).into()
    }
}

/// The gap Nodalix leaves around and between tiled windows.
pub const GAP: i32 = 8;

/// How far each new window steps from the previous one.
const CASCADE_STEP: i32 = 32;

/// A place a window can be snapped to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Snap {
    Maximized,
    Left,
    Right,
    LeftThird,
    MiddleThird,
    RightThird,
    LeftWide,
    RightWide,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Snap {
    /// Keep a window on its anchored side even during a resize. Floating,
    /// maximised and centred windows follow their current centre.
    pub fn corner(current: Option<Self>, usable: Area, center_x: i32, upper: bool) -> Self {
        let left = match current {
            Some(
                Self::Left | Self::LeftThird | Self::LeftWide | Self::TopLeft | Self::BottomLeft,
            ) => true,
            Some(
                Self::Right
                | Self::RightThird
                | Self::RightWide
                | Self::TopRight
                | Self::BottomRight,
            ) => false,
            _ => i64::from(center_x) < i64::from(usable.x) + i64::from(usable.width / 2),
        };
        match (left, upper) {
            (true, true) => Self::TopLeft,
            (true, false) => Self::BottomLeft,
            (false, true) => Self::TopRight,
            (false, false) => Self::BottomRight,
        }
    }
}

/// How close to an edge of the screen the pointer has to drag a window for it to snap.
const EDGE: i32 = 16;

/// What dragging a window to `point` asks for: the top edge maximises, the sides take a
/// half, and their ends a quarter.
pub fn edge(screen: Area, usable: Area, (x, y): (i32, i32)) -> Option<Snap> {
    let left = x < screen.x + EDGE;
    let right = x >= screen.x + screen.width - EDGE;
    let corner = usable.height / 5;
    let top = y < usable.y + corner;
    let bottom = y >= usable.y + usable.height - corner;
    match (left, right) {
        (true, _) if top => Some(Snap::TopLeft),
        (true, _) if bottom => Some(Snap::BottomLeft),
        (true, _) => Some(Snap::Left),
        (_, true) if top => Some(Snap::TopRight),
        (_, true) if bottom => Some(Snap::BottomRight),
        (_, true) => Some(Snap::Right),
        // The bar is part of the top edge.
        _ => (y < usable.y + EDGE / 2).then_some(Snap::Maximized),
    }
}

/// Inclusive column indices. Derive single and double spans from the same
/// edges so a wide tile also covers the gutter between its two columns.
fn third_span(usable: Area, first: usize, last: usize) -> Area {
    let w = usable.width.max(1);
    let h = usable.height.max(1);
    let gap = GAP.min((w - 3).max(0) / 4).min((h - 1) / 2);
    let content = w - 4 * gap;
    // Round one third to the nearest pixel without multiplying the screen
    // width. Equal side columns put any rounding difference in the middle.
    let side = (content / 3 + i32::from(content % 3 == 2)).max(1);
    // In a transient one- or two-pixel area the middle must overlap.
    let inset = (side + 2 * gap).min((w - 1) / 2);
    let left = [gap, inset, w - gap - side][first];
    let right = [gap + side, w - inset, w - gap][last];
    Area {
        x: usable.x.saturating_add(left),
        y: usable.y.saturating_add(gap),
        width: right - left,
        height: h - 2 * gap,
    }
}

/// The rectangle a snapped window takes inside the usable area of a screen.
/// Maximised windows fill it. Tiles keep the same gap outside and between them.
pub fn snapped(usable: Area, snap: Snap) -> Area {
    match snap {
        Snap::Maximized => return usable,
        Snap::LeftThird => return third_span(usable, 0, 0),
        Snap::MiddleThird => return third_span(usable, 1, 1),
        Snap::RightThird => return third_span(usable, 2, 2),
        Snap::LeftWide => return third_span(usable, 0, 1),
        Snap::RightWide => return third_span(usable, 1, 2),
        _ => {}
    }
    // Compress the gutters before reducing a tile below a single pixel.
    let gap = GAP.min((usable.width.min(usable.height) - 2).max(0) / 3);
    let inner = (usable.width - gap * 3).max(2);
    let left = inner / 2;
    let (x, width) = match snap {
        Snap::Left | Snap::TopLeft | Snap::BottomLeft => (usable.x + gap, left),
        _ => (usable.x + gap * 2 + left, inner - left),
    };
    let tall = (usable.height - gap * 2).max(1);
    let upper = (usable.height - gap * 3).max(2) / 2;
    let (y, height) = match snap {
        Snap::TopLeft | Snap::TopRight => (usable.y + gap, upper),
        Snap::BottomLeft | Snap::BottomRight => {
            (usable.y + gap * 2 + upper, (tall - gap - upper).max(1))
        }
        _ => (usable.y + gap, tall),
    };
    Area {
        x: x.min(usable.x + (usable.width - width).max(0)),
        y: y.min(usable.y + (usable.height - height).max(0)),
        width,
        height,
    }
}

/// Where the `count`th new window (from zero) of a given size opens: centred, then
/// stepping down and right so windows do not hide each other exactly, and never outside
/// the usable area.
pub fn placement(usable: Area, width: i32, height: i32, count: usize) -> (i32, i32) {
    let free_x = (usable.width - width).max(0);
    let free_y = (usable.height - height).max(0);
    let steps = (free_x / 2).min(free_y / 2) / CASCADE_STEP + 1;
    let step = i32::try_from(count).unwrap_or(0).rem_euclid(steps) * CASCADE_STEP;
    (usable.x + free_x / 2 + step, usable.y + free_y / 2 + step)
}

/// The point itself if a screen holds it, otherwise the nearest point one does.
pub fn clamp(at: Point<f64, Logical>, screens: &[Rectangle<i32, Logical>]) -> Point<f64, Logical> {
    let nearest = screens.iter().map(|screen| {
        let area = screen.to_f64();
        let inside =
            |value: f64, from: f64, size: f64| value.clamp(from, from + (size - 1.0).max(0.0));
        let to: Point<f64, Logical> = (
            inside(at.x, area.loc.x, area.size.w),
            inside(at.y, area.loc.y, area.size.h),
        )
            .into();
        let away = (to.x - at.x).powi(2) + (to.y - at.y).powi(2);
        // Within the last pixel counts as inside.
        if area.contains(at) {
            (0.0, at)
        } else {
            (away, to)
        }
    });
    nearest
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or(at, |(_, to)| to)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slide_only_moves_the_mask_and_keeps_a_clipped_filter_input() {
        let screen = (1920, 1080).into();
        for (y, height, travel) in [(3, 380, -7i32), (974, 80, 7), (1000, 68, 80)] {
            let at = |dy| Rectangle::new((310, y + dy).into(), (440, height).into());
            let patch = |dy| Backdrop::sliding(at(dy), screen, 20, dy, travel);
            let input = patch(0).unwrap().input;
            assert!(Rectangle::from_size(screen).contains_rect(input));
            for dy in 0..=travel.abs() {
                let dy = dy * travel.signum();
                let expected = Backdrop::new(at(dy), screen, 20);
                assert_eq!(patch(dy).is_some(), expected.is_some());
                if let Some(frame) = patch(dy) {
                    assert_eq!(frame.input, input);
                    assert_eq!(frame.body, expected.unwrap().body);
                    assert!(input.contains_rect(expected.unwrap().input));
                }
            }
        }
    }

    #[test]
    fn backdrop_is_padded_inside_one_output_and_uses_bounded_textures() {
        let screen = (1920, 1080).into();
        let menu = Rectangle::new((1552, 40).into(), (360, 344).into());
        let frost = Backdrop::new(menu, screen, 20).unwrap();
        assert_eq!(frost.body, menu);
        assert_eq!(
            frost.input,
            Rectangle::new((1500, 0).into(), (420, 436).into())
        );
        assert_eq!(Backdrop::working_size(frost.input.size), (105, 109).into());
        assert_eq!(Backdrop::working_size((1, 16384).into()), (1, 1024).into());
        assert!(
            Backdrop::new(
                Rectangle::new((0, 1080).into(), (350, 60).into()),
                screen,
                18
            )
            .is_none()
        );
        let partial = Backdrop::new(
            Rectangle::new((0, 1079).into(), (350, 60).into()),
            screen,
            18,
        )
        .unwrap();
        assert_eq!(partial.body.size.h, 1);
        assert_eq!(partial.input.size.h, 53);
    }

    const SCREEN: Area = Area {
        x: 0,
        y: 32,
        width: 1920,
        height: 1048,
    };

    #[test]
    fn corners_keep_the_side_on_offset_screens_and_during_a_resize() {
        for x in [-1920, 0, 1280] {
            let screen = Area { x, ..SCREEN };
            assert_eq!(Snap::corner(None, screen, x + 120, true), Snap::TopLeft);
            assert_eq!(
                Snap::corner(None, screen, x + 1200, false),
                Snap::BottomRight
            );
            assert_eq!(
                Snap::corner(Some(Snap::Right), screen, x, true),
                Snap::TopRight
            );
            assert_eq!(
                Snap::corner(Some(Snap::TopLeft), screen, x + 1400, false),
                Snap::BottomLeft
            );
        }
    }

    #[test]
    fn third_and_wide_corners_follow_the_anchor_even_before_resize_commits() {
        let screen = Area { x: -1920, ..SCREEN };
        for side in [Snap::LeftThird, Snap::LeftWide] {
            assert_eq!(
                Snap::corner(Some(side), screen, -1, false),
                Snap::BottomLeft
            );
        }
        for side in [Snap::RightThird, Snap::RightWide] {
            assert_eq!(
                Snap::corner(Some(side), screen, -1920, true),
                Snap::TopRight
            );
        }
        let middle = Some(Snap::MiddleThird);
        assert_eq!(Snap::corner(middle, screen, -961, true), Snap::TopLeft);
        assert_eq!(Snap::corner(middle, screen, -960, false), Snap::BottomRight);
    }

    #[test]
    fn thirds_are_symmetric_and_wide_tiles_cover_the_internal_gutter_exactly() {
        for width in (3..=128).chain([1365, 1366, 1919, 1920, 1921, 3440, 5120, i32::MAX]) {
            for height in [1, 2, 9, 16, 17, 1079, i32::MAX] {
                for x in [i32::MIN, -1921, 0, i32::MAX - width] {
                    let area = Area {
                        x,
                        y: -64,
                        width,
                        height,
                    };
                    let tile = |side| snapped(area, side);
                    let a = tile(Snap::LeftThird);
                    let b = tile(Snap::MiddleThird);
                    let c = tile(Snap::RightThird);
                    let ab = tile(Snap::LeftWide);
                    let bc = tile(Snap::RightWide);
                    let end = |r: Area| r.x + r.width;
                    let gap = a.x - x;
                    assert!((0..=GAP).contains(&gap));
                    if width >= 3 + 4 * GAP && height > 2 * GAP {
                        assert_eq!(gap, GAP);
                    }
                    assert_eq!(a.width, c.width);
                    assert!(a.width.abs_diff(b.width) <= 1);
                    assert_eq!(end(a) + gap, b.x);
                    assert_eq!(end(b) + gap, c.x);
                    assert_eq!(end(c) + gap, x + width);
                    assert_eq!((ab.x, end(ab)), (a.x, end(b)));
                    assert_eq!((bc.x, end(bc)), (b.x, end(c)));
                    assert_eq!(ab.width, bc.width);
                    for part in [a, b, c, ab, bc] {
                        assert!(part.width > 0 && part.height > 0);
                        assert_eq!(part.y, area.y + gap);
                        assert_eq!(part.height, height - 2 * gap);
                    }
                }
            }
        }
    }

    #[test]
    fn targets_are_positive_and_inside_the_output_even_while_it_shrinks() {
        for width in [1, 2, 8, 24, 25, 30, 1365, 1920, 3840] {
            for height in [1, 2, 9, 17, 24, 25, 1080, 2160] {
                let area = Area {
                    x: -110,
                    y: 33,
                    width,
                    height,
                };
                for side in [
                    Snap::Left,
                    Snap::Right,
                    Snap::LeftThird,
                    Snap::MiddleThird,
                    Snap::RightThird,
                    Snap::LeftWide,
                    Snap::RightWide,
                    Snap::TopLeft,
                    Snap::TopRight,
                    Snap::BottomLeft,
                    Snap::BottomRight,
                ] {
                    let tile = snapped(area, side);
                    assert!(tile.width > 0 && tile.height > 0);
                    assert!(tile.x >= area.x && tile.x + tile.width <= area.x + width);
                    assert!(tile.y >= area.y && tile.y + tile.height <= area.y + height);
                }
            }
        }
    }

    #[test]
    fn maximised_fills_the_usable_area() {
        assert_eq!(snapped(SCREEN, Snap::Maximized), SCREEN);
    }

    #[test]
    fn halves_keep_the_gap_and_do_not_overlap() {
        let left = snapped(SCREEN, Snap::Left);
        let right = snapped(SCREEN, Snap::Right);
        assert_eq!(left.x, SCREEN.x + GAP);
        assert_eq!(left.x + left.width + GAP, right.x);
        assert_eq!(right.x + right.width + GAP, SCREEN.x + SCREEN.width);
        assert_eq!(left.y, SCREEN.y + GAP);
        assert_eq!(left.height, SCREEN.height - GAP * 2);
    }

    #[test]
    fn quarters_fill_their_half_with_the_gap() {
        let top = snapped(SCREEN, Snap::TopRight);
        let bottom = snapped(SCREEN, Snap::BottomRight);
        assert_eq!(top.x, snapped(SCREEN, Snap::Right).x);
        assert_eq!(top.y + top.height + GAP, bottom.y);
        assert_eq!(bottom.y + bottom.height + GAP, SCREEN.y + SCREEN.height);
    }

    #[test]
    fn dragging_to_the_edges_snaps() {
        let screen = Area {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let at = |x, y| edge(screen, SCREEN, (x, y));
        assert_eq!(at(0, 500), Some(Snap::Left));
        assert_eq!(at(1919, 500), Some(Snap::Right));
        assert_eq!(at(900, 10), Some(Snap::Maximized));
        assert_eq!(at(3, 40), Some(Snap::TopLeft));
        assert_eq!(at(1915, 1075), Some(Snap::BottomRight));
        assert_eq!(at(900, 500), None);
    }

    #[test]
    fn the_first_window_opens_centred() {
        assert_eq!(placement(SCREEN, 920, 648, 0), (500, 232));
    }

    #[test]
    fn later_windows_cascade_and_stay_inside() {
        for count in 0..40 {
            let (x, y) = placement(SCREEN, 1600, 900, count);
            assert!(
                x >= SCREEN.x && x + 1600 <= SCREEN.x + SCREEN.width,
                "{count}: {x}"
            );
            assert!(
                y >= SCREEN.y && y + 900 <= SCREEN.y + SCREEN.height,
                "{count}: {y}"
            );
        }
        assert_ne!(
            placement(SCREEN, 800, 600, 0),
            placement(SCREEN, 800, 600, 1)
        );
    }

    #[test]
    fn a_window_larger_than_the_screen_starts_at_its_corner() {
        assert_eq!(placement(SCREEN, 4000, 3000, 3), (SCREEN.x, SCREEN.y));
    }

    #[test]
    fn the_pointer_stays_on_the_screens() {
        use smithay::utils::{Logical, Point, Rectangle};

        let screens: [Rectangle<i32, Logical>; 2] = [
            Rectangle::new((0, 0).into(), (100, 50).into()),
            Rectangle::new((100, 0).into(), (200, 100).into()),
        ];
        let to = |x: f64, y: f64| {
            let at: Point<f64, Logical> = super::clamp((x, y).into(), &screens);
            (at.x, at.y)
        };
        assert_eq!(to(50.0, 20.0), (50.0, 20.0));
        assert_eq!(to(-10.0, 20.0), (0.0, 20.0));
        assert_eq!(to(150.0, 80.0), (150.0, 80.0));
        assert_eq!(to(500.0, 500.0), (299.0, 99.0));
        // Below the short screen, the nearest screen wins.
        assert_eq!(to(20.0, 60.0), (20.0, 49.0));
    }
}
