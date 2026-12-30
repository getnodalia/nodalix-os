// SPDX-License-Identifier: GPL-3.0-or-later
//! The mosaic's arithmetic: a tree of splits that keeps where each window is and how much
//! room it has. The same rules as Nodalix's automatic tiling on the GNOME shell.

use std::collections::HashMap;

use crate::geometry::Area;

pub type Id = u64;

/// The smallest each window can be, where it says so.
pub type Sizes = HashMap<Id, (i32, i32)>;

const LEAST: i32 = 64;

/// Where something goes next to a window, or in its place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
    Center,
}

/// Where a dragged window would land.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drop {
    /// The window it goes by, or none for an edge of the whole screen.
    pub target: Option<Id>,
    pub side: Side,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Leaf(Id),
    Split {
        /// Side by side, rather than one above the other.
        row: bool,
        /// The share of the first part.
        ratio: f64,
        first: Box<Node>,
        second: Box<Node>,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tree(Option<Node>);

impl Node {
    fn ids(&self, into: &mut Vec<Id>) {
        match self {
            Node::Leaf(id) => into.push(*id),
            Node::Split { first, second, .. } => {
                first.ids(into);
                second.ids(into);
            }
        }
    }

    fn holds(&self, id: Id) -> bool {
        match self {
            Node::Leaf(own) => *own == id,
            Node::Split { first, second, .. } => first.holds(id) || second.holds(id),
        }
    }

    fn without(self, id: Id) -> Option<Node> {
        match self {
            Node::Leaf(own) => (own != id).then_some(Node::Leaf(own)),
            Node::Split {
                row,
                ratio,
                first,
                second,
            } => match (first.without(id), second.without(id)) {
                (Some(first), Some(second)) => Some(Node::Split {
                    row,
                    ratio,
                    first: Box::new(first),
                    second: Box::new(second),
                }),
                (only, other) => only.or(other),
            },
        }
    }

    /// Splits `target`, or all of this when there is none, to make room for `id`.
    fn with(self, id: Id, target: Option<Id>, side: Side) -> Node {
        if target.is_none() || matches!(self, Node::Leaf(own) if Some(own) == target) {
            let (leaf, old) = (Box::new(Node::Leaf(id)), Box::new(self));
            let before = matches!(side, Side::Left | Side::Top);
            let (first, second) = if before { (leaf, old) } else { (old, leaf) };
            return Node::Split {
                row: matches!(side, Side::Left | Side::Right | Side::Center),
                ratio: 0.5,
                first,
                second,
            };
        }
        match self {
            Node::Leaf(own) => Node::Leaf(own),
            Node::Split {
                row,
                ratio,
                first,
                second,
            } => {
                let into = |node: Box<Node>| {
                    if target.is_some_and(|target| node.holds(target)) {
                        Box::new(node.with(id, target, side))
                    } else {
                        node
                    }
                };
                Node::Split {
                    row,
                    ratio,
                    first: into(first),
                    second: into(second),
                }
            }
        }
    }

    fn swap(&mut self, a: Id, b: Id) {
        match self {
            Node::Leaf(id) if *id == a => *id = b,
            Node::Leaf(id) if *id == b => *id = a,
            Node::Leaf(_) => {}
            Node::Split { first, second, .. } => {
                first.swap(a, b);
                second.swap(a, b);
            }
        }
    }

    fn minimum(&self, gap: i32, sizes: &Sizes) -> (i32, i32) {
        match self {
            Node::Leaf(id) => sizes
                .get(id)
                .map_or((LEAST, LEAST), |&(w, h)| (w.max(LEAST), h.max(LEAST))),
            Node::Split {
                row, first, second, ..
            } => {
                let (a, b) = (first.minimum(gap, sizes), second.minimum(gap, sizes));
                if *row {
                    (a.0 + gap + b.0, a.1.max(b.1))
                } else {
                    (a.0.max(b.0), a.1 + gap + b.1)
                }
            }
        }
    }

    /// Shares `area` out, keeping every window at least as large as it asks and noting the
    /// shares that gives.
    fn lay(&mut self, area: Area, gap: i32, sizes: &Sizes, into: &mut Vec<(Id, Area)>) {
        match self {
            Node::Leaf(id) => into.push((*id, area)),
            Node::Split {
                row,
                ratio,
                first,
                second,
            } => {
                let row = *row;
                let length = if row { area.width } else { area.height };
                let available = (length - gap).max(2);
                let along = |size: (i32, i32)| if row { size.0 } else { size.1 };
                let low = along(first.minimum(gap, sizes)).min(available - 1);
                let high = (available - along(second.minimum(gap, sizes))).max(low);
                let wanted = (f64::from(available) * *ratio).round() as i32;
                let own = wanted.clamp(low, high).clamp(1, available - 1);
                *ratio = f64::from(own) / f64::from(available);
                let (mut a, mut b) = (area, area);
                if row {
                    a.width = own;
                    b.width = available - own;
                    b.x += own + gap;
                } else {
                    a.height = own;
                    b.height = available - own;
                    b.y += own + gap;
                }
                first.lay(a, gap, sizes, into);
                second.lay(b, gap, sizes, into);
            }
        }
    }

    /// Moves the split that bounds `id` on one side to `edge`, a coordinate on that axis.
    /// `along` picks a split side by side or one above the other, and `ahead` whether the
    /// window is before it. Says whether there was such a split.
    fn pull(&mut self, id: Id, along: bool, ahead: bool, edge: i32, area: Area, gap: i32) -> bool {
        let Node::Split {
            row,
            ratio,
            first,
            second,
        } = self
        else {
            return false;
        };
        let row = *row;
        let available = (if row { area.width } else { area.height } - gap).max(2);
        let own = (f64::from(available) * *ratio).round() as i32;
        let (mut a, mut b) = (area, area);
        if row {
            a.width = own;
            b.width = available - own;
            b.x += own + gap;
        } else {
            a.height = own;
            b.height = available - own;
            b.y += own + gap;
        }
        let in_first = first.holds(id);
        // The split nearest to the window wins, so look further down first.
        let (child, part) = if in_first { (first, a) } else { (second, b) };
        if child.pull(id, along, ahead, edge, part, gap) {
            return true;
        }
        if row != along || in_first != ahead {
            return false;
        }
        let start = if row { area.x } else { area.y };
        // Before the split the edge is where it starts, after it past the gap.
        let at = if ahead { edge } else { edge - gap };
        *ratio = (f64::from(at - start) / f64::from(available)).clamp(0.0, 1.0);
        true
    }
}

/// Which edges of a window are being pulled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pulled {
    pub left: bool,
    pub right: bool,
    pub top: bool,
    pub bottom: bool,
}

impl Tree {
    pub fn ids(&self) -> Vec<Id> {
        let mut ids = Vec::new();
        if let Some(root) = &self.0 {
            root.ids(&mut ids);
        }
        ids
    }

    pub fn remove(&mut self, id: Id) {
        self.0 = self.0.take().and_then(|root| root.without(id));
    }

    pub fn insert(&mut self, id: Id, target: Option<Id>, side: Side) {
        self.0 = Some(match self.0.take() {
            None => Node::Leaf(id),
            Some(root) => root.with(id, target, side),
        });
    }

    pub fn fits(&self, area: Area, gap: i32, sizes: &Sizes) -> bool {
        self.0.as_ref().is_none_or(|root| {
            let (width, height) = root.minimum(gap, sizes);
            width <= area.width && height <= area.height
        })
    }

    pub fn lay(&mut self, area: Area, gap: i32, sizes: &Sizes) -> Vec<(Id, Area)> {
        let mut places = Vec::new();
        if let Some(root) = &mut self.0 {
            root.lay(area, gap, sizes, &mut places);
        }
        places
    }

    /// Adds a window by splitting the largest one that has room for two, the one in use
    /// first among equals. A window that fits nowhere is left out, to float.
    pub fn add(&mut self, id: Id, area: Area, gap: i32, sizes: &Sizes, used: Option<Id>) -> bool {
        if self.0.is_none() {
            self.0 = Some(Node::Leaf(id));
            return true;
        }
        let mut places = self.clone().lay(area, gap, sizes);
        places.sort_by_key(|(own, a)| {
            (
                std::cmp::Reverse(i64::from(a.width) * i64::from(a.height)),
                Some(*own) != used,
            )
        });
        for (target, place) in places {
            let across = if place.width >= place.height {
                [Side::Right, Side::Bottom]
            } else {
                [Side::Bottom, Side::Right]
            };
            for side in across {
                let mut tried = self.clone();
                tried.insert(id, Some(target), side);
                if tried.fits(area, gap, sizes) {
                    *self = tried;
                    return true;
                }
            }
        }
        false
    }

    /// Takes a window of this tree to where it was dropped.
    pub fn move_to(&mut self, id: Id, drop: Drop) {
        if drop.target == Some(id) {
            return;
        }
        let ids = self.ids();
        if drop.side == Side::Center
            && let Some(target) = drop.target
            && ids.contains(&id)
            && ids.contains(&target)
        {
            if let Some(root) = &mut self.0 {
                root.swap(id, target);
            }
            return;
        }
        self.remove(id);
        self.insert(id, drop.target, drop.side);
    }

    /// Follows the pulled edges of a window to `frame`, where the program would be.
    pub fn resize(
        &mut self,
        id: Id,
        pulled: Pulled,
        frame: Area,
        area: Area,
        gap: i32,
        sizes: &Sizes,
    ) {
        let edges = [
            (pulled.left, true, false, frame.x),
            (pulled.right, true, true, frame.x + frame.width),
            (pulled.top, false, false, frame.y),
            (pulled.bottom, false, true, frame.y + frame.height),
        ];
        for (held, along, ahead, edge) in edges {
            if held && let Some(root) = &mut self.0 {
                root.pull(id, along, ahead, edge, area, gap);
            }
        }
        // Holds every window at its least size.
        self.lay(area, gap, sizes);
    }
}

fn holds(area: Area, x: i32, y: i32) -> bool {
    x >= area.x && y >= area.y && x < area.x + area.width && y < area.y + area.height
}

/// Where a window dragged to a point would land: an edge of the whole screen, beside a
/// window, or in its place when dropped near its middle.
pub fn drop_target(
    places: &[(Id, Area)],
    area: Area,
    (x, y): (i32, i32),
    dragged: Id,
) -> Option<Drop> {
    if !holds(area, x, y) {
        return None;
    }
    let sides = [Side::Left, Side::Right, Side::Top, Side::Bottom];
    let nearest = |distances: [f64; 4]| {
        sides
            .into_iter()
            .zip(distances)
            .fold((Side::Left, f64::MAX), |best, next| {
                if next.1 < best.1 { next } else { best }
            })
    };
    let edge = 32.0_f64
        .min(f64::from(area.width) * 0.04)
        .min(f64::from(area.height) * 0.04);
    let (side, away) = nearest([
        f64::from(x - area.x),
        f64::from(area.x + area.width - x),
        f64::from(y - area.y),
        f64::from(area.y + area.height - y),
    ]);
    if away < edge {
        return Some(Drop { target: None, side });
    }
    let (id, place) = places
        .iter()
        .find(|(id, place)| *id != dragged && holds(*place, x, y))?;
    let (width, height) = (f64::from(place.width), f64::from(place.height));
    let (side, away) = nearest([
        f64::from(x - place.x) / width,
        f64::from(place.x + place.width - x) / width,
        f64::from(y - place.y) / height,
        f64::from(place.y + place.height - y) / height,
    ]);
    Some(Drop {
        target: Some(*id),
        side: if away < 0.28 { side } else { Side::Center },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: Area = Area {
        x: 8,
        y: 40,
        width: 1904,
        height: 1032,
    };

    fn tree(count: Id) -> Tree {
        let mut tree = Tree::default();
        for id in 1..=count {
            assert!(tree.add(id, ROOM, 8, &Sizes::new(), Some(id - 1)));
        }
        tree
    }

    fn place(tree: &mut Tree, id: Id) -> Area {
        tree.lay(ROOM, 8, &Sizes::new())
            .into_iter()
            .find(|(own, _)| *own == id)
            .expect("in the tree")
            .1
    }

    #[test]
    fn four_windows_make_quarters() {
        let mut tree = tree(4);
        let places = tree.lay(ROOM, 8, &Sizes::new());
        assert_eq!(places.len(), 4);
        for (_, place) in &places {
            assert_eq!((place.width, place.height), (948, 512));
        }
    }

    #[test]
    fn two_windows_share_the_width_with_the_gap_between() {
        let mut tree = tree(2);
        let (a, b) = (place(&mut tree, 1), place(&mut tree, 2));
        assert_eq!(a.x + a.width + 8, b.x);
        assert_eq!(b.x + b.width, ROOM.x + ROOM.width);
        assert_eq!(a.height, ROOM.height);
    }

    #[test]
    fn closing_a_window_gives_its_room_back() {
        let mut tree = tree(2);
        tree.remove(1);
        assert_eq!(place(&mut tree, 2), ROOM);
        tree.remove(2);
        assert_eq!(tree, Tree::default());
    }

    #[test]
    fn a_window_too_large_to_fit_is_left_floating() {
        let mut sizes = Sizes::new();
        sizes.insert(1, (1500, 900));
        sizes.insert(2, (1500, 900));
        let mut tree = Tree::default();
        assert!(tree.add(1, ROOM, 8, &sizes, None));
        assert!(!tree.add(2, ROOM, 8, &sizes, None));
        assert_eq!(tree.ids(), [1]);
    }

    #[test]
    fn a_least_width_is_respected() {
        let mut sizes = Sizes::new();
        sizes.insert(2, (1200, 0));
        let mut tree = tree(2);
        let places = tree.lay(ROOM, 8, &sizes);
        assert_eq!(places[1].1.width, 1200);
        assert_eq!(places[0].1.width, ROOM.width - 8 - 1200);
    }

    #[test]
    fn pulling_the_shared_edge_moves_both() {
        let mut tree = tree(2);
        let pulled = Pulled {
            right: true,
            ..Pulled::default()
        };
        let frame = Area {
            width: 1200,
            ..place(&mut tree, 1)
        };
        tree.resize(1, pulled, frame, ROOM, 8, &Sizes::new());
        assert_eq!(place(&mut tree, 1).width, 1200);
        assert_eq!(place(&mut tree, 2).x, ROOM.x + 1208);
        // From the other side of the same edge.
        let pulled = Pulled {
            left: true,
            ..Pulled::default()
        };
        let frame = Area {
            x: ROOM.x + 608,
            ..place(&mut tree, 2)
        };
        tree.resize(2, pulled, frame, ROOM, 8, &Sizes::new());
        assert_eq!(place(&mut tree, 1).width, 600);
    }

    #[test]
    fn an_outer_edge_stays_on_the_screen() {
        let mut tree = tree(2);
        let before = tree.clone();
        let pulled = Pulled {
            left: true,
            ..Pulled::default()
        };
        let frame = Area {
            x: 300,
            ..place(&mut tree, 1)
        };
        tree.resize(1, pulled, frame, ROOM, 8, &Sizes::new());
        assert_eq!(tree.lay(ROOM, 8, &Sizes::new()), {
            let mut before = before;
            before.lay(ROOM, 8, &Sizes::new())
        });
    }

    #[test]
    fn dropping_in_the_middle_swaps_and_on_a_side_splits() {
        let mut tree = tree(2);
        let places = tree.lay(ROOM, 8, &Sizes::new());
        let middle = |a: Area| (a.x + a.width / 2, a.y + a.height / 2);
        let drop = drop_target(&places, ROOM, middle(places[1].1), 1).expect("over the other");
        assert_eq!((drop.target, drop.side), (Some(2), Side::Center));
        tree.move_to(1, drop);
        assert_eq!(tree.ids(), [2, 1]);

        let below = (
            places[0].1.x + 400,
            places[0].1.y + places[0].1.height - 100,
        );
        let drop = drop_target(&places, ROOM, below, 2).expect("near its bottom");
        assert_eq!((drop.target, drop.side), (Some(1), Side::Bottom));
        tree.move_to(2, drop);
        assert!(place(&mut tree, 2).y > place(&mut tree, 1).y);
        assert_eq!(place(&mut tree, 1).width, ROOM.width);
    }

    #[test]
    fn dropping_at_the_edge_of_the_screen_takes_a_whole_side() {
        let mut tree = tree(3);
        let places = tree.lay(ROOM, 8, &Sizes::new());
        let drop = drop_target(&places, ROOM, (ROOM.x + 5, 500), 3).expect("at the left edge");
        assert_eq!((drop.target, drop.side), (None, Side::Left));
        tree.move_to(3, drop);
        let own = place(&mut tree, 3);
        assert_eq!((own.x, own.height), (ROOM.x, ROOM.height));
        assert_eq!(drop_target(&places, ROOM, (0, 0), 3), None);
    }
}
