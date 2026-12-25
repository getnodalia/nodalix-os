// SPDX-License-Identifier: GPL-3.0-or-later
//! What the person marks on the frozen screen.

use egui::{Pos2, Rect, Vec2};

/// A drag shorter than this is a click.
const CLICK: f32 = 6.0;

/// What is to be kept of a screen, from where the press began to where it ended. A click
/// without a drag means the whole screen.
pub fn marked(from: Pos2, to: Pos2, screen: Vec2) -> Rect {
    let whole = Rect::from_min_size(Pos2::ZERO, screen);
    if (to - from).length() < CLICK {
        return whole;
    }
    Rect::from_two_pos(from, to).intersect(whole)
}

/// A rectangle of the screen as one of the picture's dots: left, top, width and height.
/// The picture may be finer than the screen's points.
pub fn dots(area: Rect, screen: Vec2, picture: [u32; 2]) -> [u32; 4] {
    let scale = [
        picture[0] as f32 / screen.x.max(1.0),
        picture[1] as f32 / screen.y.max(1.0),
    ];
    let at = |value: f32, axis: usize| (value * scale[axis]).round().max(0.0) as u32;
    let left = at(area.min.x, 0);
    let top = at(area.min.y, 1);
    [
        left,
        top,
        at(area.max.x, 0).saturating_sub(left),
        at(area.max.y, 1).saturating_sub(top),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

    #[test]
    fn a_drag_marks_its_area_whichever_way_it_goes() {
        let screen = vec2(800.0, 600.0);
        let area = marked(pos2(300.0, 200.0), pos2(100.0, 50.0), screen);
        assert_eq!(
            area,
            Rect::from_min_max(pos2(100.0, 50.0), pos2(300.0, 200.0))
        );
        let past = marked(pos2(700.0, 500.0), pos2(900.0, 700.0), screen);
        assert_eq!(past.max, pos2(800.0, 600.0));
    }

    #[test]
    fn a_click_takes_the_whole_screen() {
        let screen = vec2(800.0, 600.0);
        let area = marked(pos2(10.0, 10.0), pos2(12.0, 11.0), screen);
        assert_eq!(area, Rect::from_min_size(Pos2::ZERO, screen));
    }

    #[test]
    fn a_finer_picture_is_cut_at_its_own_dots() {
        let area = Rect::from_min_max(pos2(100.0, 50.0), pos2(300.0, 200.0));
        assert_eq!(
            dots(area, vec2(800.0, 600.0), [1600, 1200]),
            [200, 100, 400, 300]
        );
    }
}
