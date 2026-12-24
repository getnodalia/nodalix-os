// SPDX-License-Identifier: GPL-3.0-or-later
//! Where windows go. Plain arithmetic, kept apart from the compositor so it can be tested.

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
}
