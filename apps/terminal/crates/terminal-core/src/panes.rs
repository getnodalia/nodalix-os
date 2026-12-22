// SPDX-License-Identifier: GPL-3.0-or-later
//! Which pane of a split tab the focus moves to.

/// Where a pane sits inside its tab, in any unit.
#[derive(Debug, Clone, Copy)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

/// The pane next to `from` in that direction: the closest one that shares part of its edge, and
/// of several equally close, the one that shares the most.
pub fn neighbour(panes: &[Rect], from: usize, direction: Direction) -> Option<usize> {
    let here = panes.get(from)?;
    panes
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != from)
        .filter_map(|(i, there)| {
            let (gap, shared) = match direction {
                Direction::Left => (here.x - (there.x + there.w), overlap_y(here, there)),
                Direction::Right => (there.x - (here.x + here.w), overlap_y(here, there)),
                Direction::Up => (here.y - (there.y + there.h), overlap_x(here, there)),
                Direction::Down => (there.y - (here.y + here.h), overlap_x(here, there)),
            };
            (gap > -1.0 && shared > 0.0).then_some((i, gap, shared))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1).then(b.2.total_cmp(&a.2)))
        .map(|(i, _, _)| i)
}

fn overlap_x(a: &Rect, b: &Rect) -> f64 {
    (a.x + a.w).min(b.x + b.w) - a.x.max(b.x)
}

fn overlap_y(a: &Rect, b: &Rect) -> f64 {
    (a.y + a.h).min(b.y + b.h) - a.y.max(b.y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }

    // One pane on the left, two stacked on the right, with 1 px handles between them.
    fn three() -> [Rect; 3] {
        [
            rect(0.0, 0.0, 400.0, 600.0),
            rect(401.0, 0.0, 400.0, 200.0),
            rect(401.0, 201.0, 400.0, 399.0),
        ]
    }

    #[test]
    fn right_picks_the_neighbour_that_shares_the_most_edge() {
        assert_eq!(neighbour(&three(), 0, Direction::Right), Some(2));
    }

    #[test]
    fn left_up_and_down_reach_the_adjacent_pane() {
        let panes = three();
        assert_eq!(neighbour(&panes, 1, Direction::Left), Some(0));
        assert_eq!(neighbour(&panes, 2, Direction::Up), Some(1));
        assert_eq!(neighbour(&panes, 1, Direction::Down), Some(2));
    }

    #[test]
    fn the_nearest_pane_wins_over_a_wider_one_behind_it() {
        let row = [
            rect(0.0, 0.0, 100.0, 100.0),
            rect(101.0, 0.0, 50.0, 100.0),
            rect(152.0, 0.0, 500.0, 100.0),
        ];
        assert_eq!(neighbour(&row, 0, Direction::Right), Some(1));
        assert_eq!(neighbour(&row, 2, Direction::Left), Some(1));
    }

    #[test]
    fn nothing_that_way_leaves_the_focus_where_it_is() {
        let panes = three();
        assert_eq!(neighbour(&panes, 0, Direction::Left), None);
        assert_eq!(neighbour(&panes, 1, Direction::Up), None);
        assert_eq!(neighbour(&panes, 7, Direction::Up), None);
    }
}
