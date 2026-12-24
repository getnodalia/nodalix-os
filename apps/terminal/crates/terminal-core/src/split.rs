// SPDX-License-Identifier: GPL-3.0-or-later
//! How the panes of a tab share its space: each split halves one pane's room, side by side or
//! one above the other.

use crate::panes::Rect;

/// The least of a split either side keeps.
const LEAST: f64 = 0.1;

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Pane(u64),
    Split {
        side_by_side: bool,
        /// The part of the room the first side has.
        ratio: f64,
        first: Box<Node>,
        second: Box<Node>,
    },
}

/// The line between the two sides of a split, to be dragged.
#[derive(Debug, Clone)]
pub struct Divider {
    /// Which side to take at each split on the way to this one.
    pub path: Vec<bool>,
    pub side_by_side: bool,
    pub line: Rect,
    /// The room the split shares out.
    pub area: Rect,
}

impl Node {
    pub fn panes(&self) -> Vec<u64> {
        match self {
            Node::Pane(id) => vec![*id],
            Node::Split { first, second, .. } => {
                let mut all = first.panes();
                all.extend(second.panes());
                all
            }
        }
    }

    /// Puts `new` after `target`, giving each half of its room.
    pub fn split(&mut self, target: u64, new: u64, side_by_side: bool) -> bool {
        match self {
            Node::Pane(id) if *id == target => {
                *self = Node::Split {
                    side_by_side,
                    ratio: 0.5,
                    first: Box::new(Node::Pane(target)),
                    second: Box::new(Node::Pane(new)),
                };
                true
            }
            Node::Pane(_) => false,
            Node::Split { first, second, .. } => {
                first.split(target, new, side_by_side) || second.split(target, new, side_by_side)
            }
        }
    }

    /// Takes `target` out, giving its room to the other side. Answers with the pane that takes
    /// the keyboard, or nothing when `target` is not there or is the only one.
    pub fn remove(&mut self, target: u64) -> Option<u64> {
        let Node::Split { first, second, .. } = self else {
            return None;
        };
        let other = if **first == Node::Pane(target) {
            second
        } else if **second == Node::Pane(target) {
            first
        } else {
            return first.remove(target).or_else(|| second.remove(target));
        };
        let other = std::mem::replace(other.as_mut(), Node::Pane(target));
        let next = other.panes().first().copied();
        *self = other;
        next
    }

    /// Where every pane and divider goes inside `area`, with `gap` between the sides.
    pub fn layout(&self, area: Rect, gap: f64) -> (Vec<(u64, Rect)>, Vec<Divider>) {
        let mut panes = Vec::new();
        let mut dividers = Vec::new();
        self.place(area, gap, &mut Vec::new(), &mut panes, &mut dividers);
        (panes, dividers)
    }

    fn place(
        &self,
        area: Rect,
        gap: f64,
        path: &mut Vec<bool>,
        panes: &mut Vec<(u64, Rect)>,
        dividers: &mut Vec<Divider>,
    ) {
        match self {
            Node::Pane(id) => panes.push((*id, area)),
            Node::Split {
                side_by_side,
                ratio,
                first,
                second,
            } => {
                let room = if *side_by_side { area.w } else { area.h };
                let taken = ((room - gap) * ratio).round().max(0.0);
                let rest = (room - gap - taken).max(0.0);
                let part = |start: f64, length: f64| {
                    if *side_by_side {
                        Rect {
                            x: area.x + start,
                            w: length,
                            ..area
                        }
                    } else {
                        Rect {
                            y: area.y + start,
                            h: length,
                            ..area
                        }
                    }
                };
                dividers.push(Divider {
                    path: path.clone(),
                    side_by_side: *side_by_side,
                    line: part(taken, gap),
                    area,
                });
                for (side, node, room) in [
                    (false, first, part(0.0, taken)),
                    (true, second, part(taken + gap, rest)),
                ] {
                    path.push(side);
                    node.place(room, gap, path, panes, dividers);
                    path.pop();
                }
            }
        }
    }

    /// Moves the divider of the split at `path` to `ratio`.
    pub fn set_ratio(&mut self, path: &[bool], to: f64) {
        let Node::Split {
            ratio,
            first,
            second,
            ..
        } = self
        else {
            return;
        };
        match path.split_first() {
            None => *ratio = to.clamp(LEAST, 1.0 - LEAST),
            Some((false, rest)) => first.set_ratio(rest, to),
            Some((true, rest)) => second.set_ratio(rest, to),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect {
        x: 0.0,
        y: 0.0,
        w: 101.0,
        h: 101.0,
    };

    fn rects(node: &Node) -> Vec<(u64, f64, f64, f64, f64)> {
        let (panes, _) = node.layout(AREA, 1.0);
        panes
            .iter()
            .map(|(id, r)| (*id, r.x, r.y, r.w, r.h))
            .collect()
    }

    #[test]
    fn splitting_halves_and_removing_gives_back() {
        let mut tree = Node::Pane(1);
        assert!(tree.split(1, 2, true));
        assert!(tree.split(2, 3, false));
        assert!(!tree.split(9, 4, true));
        assert_eq!(tree.panes(), [1, 2, 3]);
        assert_eq!(
            rects(&tree),
            [
                (1, 0.0, 0.0, 50.0, 101.0),
                (2, 51.0, 0.0, 50.0, 50.0),
                (3, 51.0, 51.0, 50.0, 50.0)
            ]
        );
        assert_eq!(tree.remove(1), Some(2));
        assert_eq!(rects(&tree)[0], (2, 0.0, 0.0, 101.0, 50.0));
        assert_eq!(tree.remove(3), Some(2));
        assert_eq!(tree, Node::Pane(2));
        assert_eq!(tree.remove(2), None, "the last pane stays: the tab goes");
    }

    #[test]
    fn a_divider_is_dragged_within_bounds() {
        let mut tree = Node::Pane(1);
        tree.split(1, 2, true);
        tree.split(2, 3, false);
        let (_, dividers) = tree.layout(AREA, 1.0);
        assert_eq!(dividers.len(), 2);
        assert_eq!(dividers[1].path, [true]);
        tree.set_ratio(&dividers[1].path, 0.0);
        assert_eq!(rects(&tree)[1].4, 10.0);
        tree.set_ratio(&[], 0.75);
        assert_eq!(rects(&tree)[0].3, 75.0);
    }
}
