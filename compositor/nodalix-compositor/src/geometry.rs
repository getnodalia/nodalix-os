// SPDX-License-Identifier: GPL-3.0-or-later
//! Where windows go. Plain arithmetic, kept apart from the compositor so it can be tested.

use smithay::utils::{Logical, Point, Rectangle};

/// A rectangle in logical pixels: the unit windows are placed in, whatever the screen's scale.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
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
}

/// The rectangle a snapped window takes inside the usable area of a screen.
/// Maximised windows fill it; halves keep the same gap outside and between them.
pub fn snapped(usable: Area, snap: Snap) -> Area {
    if snap == Snap::Maximized {
        return usable;
    }
    let inner = (usable.width - GAP * 3).max(2);
    let left = inner / 2;
    let (x, width) = match snap {
        Snap::Left => (usable.x + GAP, left),
        _ => (usable.x + GAP * 2 + left, inner - left),
    };
    Area {
        x,
        y: usable.y + GAP,
        width,
        height: (usable.height - GAP * 2).max(1),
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

    const SCREEN: Area = Area {
        x: 0,
        y: 32,
        width: 1920,
        height: 1048,
    };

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
