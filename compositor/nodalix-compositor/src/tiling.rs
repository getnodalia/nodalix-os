// SPDX-License-Identifier: GPL-3.0-or-later
//! The mosaic's arithmetic: a tree of splits that keeps where each window is and how much
//! room it has. The same rules as Nodalix's automatic tiling on the GNOME shell.

use std::collections::HashMap;

use crate::geometry::Area;

#[path = "tiling/pack.rs"]
mod pack;

pub type Id = u64;

/// The smallest each window can be, where it says so.
pub type Sizes = HashMap<Id, (i32, i32)>;

const LEAST: i32 = 64;
pub const MAX_TILES: usize = 8;
const SMALL_TILES: usize = 4;

// Clients report signed 32-bit sizes. A sum of valid minima can exceed
// i32::MAX and must still compare larger than even the widest output.
#[derive(Clone, Copy)]
struct Minimum(i64, i64);

impl Minimum {
    fn leaf(id: Id, sizes: &Sizes) -> Self {
        let (w, h) = sizes.get(&id).copied().unwrap_or_default();
        Self(i64::from(w.max(LEAST)), i64::from(h.max(LEAST)))
    }

    fn join(self, next: Self, row: bool, gap: i32) -> Self {
        let gap = i64::from(gap.max(0));
        if row {
            Self(self.0 + gap + next.0, self.1.max(next.1))
        } else {
            Self(self.0.max(next.0), self.1 + gap + next.1)
        }
    }

    fn fits(self, area: Area) -> bool {
        self.0 <= i64::from(area.width) && self.1 <= i64::from(area.height)
    }

    /// Minimise the larger fraction of the display needed by a fitting
    /// layout, without division.
    fn score(self, area: Area) -> i64 {
        (self.0 * i64::from(area.height)).max(self.1 * i64::from(area.width))
    }
}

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

    fn minimum(&self, gap: i32, sizes: &Sizes) -> Minimum {
        match self {
            Node::Leaf(id) => Minimum::leaf(*id, sizes),
            Node::Split {
                row, first, second, ..
            } => first
                .minimum(gap, sizes)
                .join(second.minimum(gap, sizes), *row, gap),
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
                let available = length.saturating_sub(gap).max(2);
                let along = |size: Minimum| {
                    let length = if row { size.0 } else { size.1 };
                    length.min(i64::from(available - 1)) as i32
                };
                let low = along(first.minimum(gap, sizes));
                let high = (available - along(second.minimum(gap, sizes))).max(low);
                let wanted = (f64::from(available) * *ratio).round() as i32;
                let own = wanted.clamp(low, high).clamp(1, available - 1);
                *ratio = f64::from(own) / f64::from(available);
                let (mut a, mut b) = (area, area);
                if row {
                    a.width = own;
                    b.width = available - own;
                    b.x = b.x.saturating_add(own).saturating_add(gap);
                } else {
                    a.height = own;
                    b.height = available - own;
                    b.y = b.y.saturating_add(own).saturating_add(gap);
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
        let length = if row { area.width } else { area.height };
        let available = length.saturating_sub(gap).max(2);
        let own = (f64::from(available) * *ratio).round() as i32;
        let (mut a, mut b) = (area, area);
        if row {
            a.width = own;
            b.width = available - own;
            b.x = b.x.saturating_add(own).saturating_add(gap);
        } else {
            a.height = own;
            b.height = available - own;
            b.y = b.y.saturating_add(own).saturating_add(gap);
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
        let at = f64::from(edge) - if ahead { 0.0 } else { f64::from(gap) };
        *ratio = ((at - f64::from(start)) / f64::from(available)).clamp(0.0, 1.0);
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

/// One operation in a bottom-up layout. A joined pair occupies the
/// first slot. The second slot becomes empty.
#[derive(Clone, Copy, Default)]
struct Join {
    first: usize,
    second: usize,
    row: bool,
}

type Steps = [Join; SMALL_TILES - 1];

/// Search only after the current tree and local insertions fail. With
/// four leaves there are at most three joins. Test only sizes on the
/// stack and allocate nodes once, for the winning arrangement.
struct Search {
    area: Area,
    gap: i32,
    ordered: bool,
    best: Option<(i64, Steps)>,
}

impl Search {
    fn visit(
        &mut self,
        parts: [Option<Minimum>; SMALL_TILES],
        mut steps: Steps,
        depth: usize,
        left: usize,
    ) {
        for (i, &first) in parts.iter().enumerate() {
            let Some(a) = first else { continue };
            for (j, &second) in parts.iter().enumerate().skip(i + 1) {
                let Some(b) = second else { continue };
                for row in [true, false] {
                    let size = a.join(b, row, self.gap);
                    if !size.fits(self.area) {
                        continue;
                    }
                    steps[depth] = Join {
                        first: i,
                        second: j,
                        row,
                    };
                    if left == 2 {
                        let score = size.score(self.area);
                        if self.best.is_none_or(|(best, _)| score < best) {
                            self.best = Some((score, steps));
                        }
                    } else {
                        let mut next = parts;
                        next[i] = Some(size);
                        next[j] = None;
                        self.visit(next, steps, depth + 1, left - 1);
                    }
                }
                // Joining neighbours generates all trees in leaf order.
                // Try non-neighbours only if that whole pass failed.
                if self.ordered {
                    break;
                }
            }
        }
    }

    fn arrange(ids: &[Id], area: Area, gap: i32, sizes: &Sizes) -> Option<Node> {
        debug_assert!((2..=SMALL_TILES).contains(&ids.len()));
        let parts = std::array::from_fn(|i| ids.get(i).map(|&id| Minimum::leaf(id, sizes)));
        let mut search = Self {
            area,
            gap,
            ordered: true,
            best: None,
        };
        search.visit(parts, Steps::default(), 0, ids.len());
        if search.best.is_none() {
            search.ordered = false;
            search.visit(parts, Steps::default(), 0, ids.len());
        }
        let (_, steps) = search.best?;
        let mut nodes: [Option<Node>; SMALL_TILES] =
            std::array::from_fn(|i| ids.get(i).copied().map(Node::Leaf));
        for Join { first, second, row } in steps.into_iter().take(ids.len() - 1) {
            nodes[first] = Some(Node::Split {
                row,
                ratio: 0.5,
                first: Box::new(nodes[first].take()?),
                second: Box::new(nodes[second].take()?),
            });
        }
        nodes[0].take()
    }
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
        self.0
            .as_ref()
            .is_none_or(|root| root.minimum(gap, sizes).fits(area))
    }

    pub fn lay(&mut self, area: Area, gap: i32, sizes: &Sizes) -> Vec<(Id, Area)> {
        let mut places = Vec::new();
        if let Some(root) = &mut self.0 {
            root.lay(area, gap.max(0), sizes, &mut places);
        }
        places
    }

    /// Keep a valid manual layout intact. Priorities decide admission,
    /// not visual order. Additional candidates may fill a vacant slot
    /// even if a higher-priority client cannot share the screen.
    pub fn reconcile(
        &mut self,
        candidates: &[Id],
        area: Area,
        gap: i32,
        sizes: &Sizes,
        used: Option<Id>,
        limit: usize,
    ) {
        let limit = limit.min(MAX_TILES);
        if limit == 0 {
            self.0 = None;
            return;
        }
        let eligible = candidates
            .iter()
            .copied()
            .filter(|&id| Minimum::leaf(id, sizes).fits(area));
        let mut wanted = Vec::with_capacity(limit);
        for id in eligible.clone() {
            if !wanted.contains(&id) {
                wanted.push(id);
                if wanted.len() == limit {
                    break;
                }
            }
        }
        let old = self.ids();
        if old.len() == wanted.len()
            && old.iter().all(|id| wanted.contains(id))
            && self.fits(area, gap, sizes)
        {
            return;
        }
        let arrange = |wanted: &[Id]| {
            let mut kept = self.clone();
            for &id in &old {
                if !wanted.contains(&id) {
                    kept.remove(id);
                }
            }
            let mut order = kept.ids();
            let existing = order.len();
            order.extend(wanted.iter().filter(|id| !old.contains(id)).copied());
            if kept.fits(area, gap, sizes)
                && order[existing..]
                    .iter()
                    .all(|&id| kept.add(id, area, gap, sizes, used))
            {
                return Some(kept);
            }
            let root = if order.len() <= SMALL_TILES {
                Search::arrange(&order, area, gap, sizes)
            } else {
                pack::arrange(&order, area, gap, sizes, self.0.as_ref())
            };
            root.map(|root| Self(Some(root)))
        };
        if let Some(full) = arrange(&wanted) {
            *self = full;
            return;
        }
        // Never explore permutations of the full application list. Test
        // each candidate against the higher-priority windows already kept.
        wanted.clear();
        let mut next = Self::default();
        for id in eligible {
            if wanted.contains(&id) {
                continue;
            }
            wanted.push(id);
            if let Some(trial) = arrange(&wanted) {
                next = trial;
                if wanted.len() == limit {
                    break;
                }
            } else {
                wanted.pop();
            }
        }
        *self = next;
    }

    /// Adds a window by splitting the largest one that has room for two, the one in use
    /// first among equals. A window that fits nowhere is left out, to float.
    pub fn add(&mut self, id: Id, area: Area, gap: i32, sizes: &Sizes, used: Option<Id>) -> bool {
        if !Minimum::leaf(id, sizes).fits(area)
            || self.0.as_ref().is_some_and(|root| root.holds(id))
        {
            return false;
        }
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
        // A wide window may need a full row beside the entire existing
        // group. Preserve that group's manual ratios before rebuilding.
        for side in [Side::Right, Side::Bottom] {
            let mut tried = self.clone();
            tried.insert(id, None, side);
            if tried.fits(area, gap, sizes) {
                *self = tried;
                return true;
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
        let gap = gap.max(0);
        let edges = [
            (pulled.left, true, false, frame.x),
            (
                pulled.right,
                true,
                true,
                frame.x.saturating_add(frame.width),
            ),
            (pulled.top, false, false, frame.y),
            (
                pulled.bottom,
                false,
                true,
                frame.y.saturating_add(frame.height),
            ),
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

    fn check_layout(tree: &mut Tree, area: Area, sizes: &Sizes) {
        assert!(tree.fits(area, 8, sizes));
        let places = tree.lay(area, 8, sizes);
        for (i, &(id, p)) in places.iter().enumerate() {
            assert!(Minimum::leaf(id, sizes).fits(p));
            assert!(p.x >= area.x && p.y >= area.y);
            assert!(p.x + p.width <= area.x + area.width);
            assert!(p.y + p.height <= area.y + area.height);
            for &(other, q) in &places[..i] {
                assert_ne!(id, other);
                assert!(
                    p.x + p.width + 8 <= q.x
                        || q.x + q.width + 8 <= p.x
                        || p.y + p.height + 8 <= q.y
                        || q.y + q.height + 8 <= p.y
                );
            }
        }
    }

    #[test]
    fn manual_ratios_survive_focus_changes_and_adding_a_full_width_row() {
        let sizes = Sizes::from([(1, (640, 480)), (2, (640, 480)), (3, (ROOM.width, 320))]);
        let mut layout = tree(2);
        layout.resize(
            1,
            Pulled {
                right: true,
                ..Pulled::default()
            },
            Area {
                width: 1200,
                ..ROOM
            },
            ROOM,
            8,
            &sizes,
        );
        let original = layout.clone();
        layout.reconcile(&[2, 1], ROOM, 8, &sizes, Some(2), 4);
        assert_eq!(layout, original);
        layout.reconcile(&[3, 2, 1], ROOM, 8, &sizes, Some(1), 4);
        assert_eq!(layout.ids(), [1, 2, 3]);
        check_layout(&mut layout, ROOM, &sizes);
        layout.reconcile(&[1, 2], ROOM, 8, &sizes, None, 4);
        assert_eq!(layout, original);
    }

    #[test]
    fn changing_outputs_rebuilds_splits_without_reordering_the_windows() {
        let mut layout = tree(4);
        let before = layout.ids();
        let sizes = Sizes::from([
            (1, (800, 340)),
            (2, (800, 340)),
            (3, (800, 340)),
            (4, (800, 340)),
        ]);
        for (width, height) in [(960, 1512), (3400, 460), (1920, 1080)] {
            let area = Area {
                x: -width,
                y: -160,
                width,
                height,
            };
            layout.reconcile(&[4, 3, 2, 1], area, 8, &sizes, Some(4), 4);
            assert_eq!(layout.ids(), before);
            check_layout(&mut layout, area, &sizes);
            let stable = layout.clone();
            layout.reconcile(&[1, 2, 3, 4], area, 8, &sizes, Some(2), 4);
            assert_eq!(layout, stable);
        }
    }

    #[test]
    fn five_to_eight_tiles_follow_a_portrait_grid_and_ultrawide_output_in_order() {
        for count in 5..=8 {
            let mut layout = Tree::default();
            let ids: Vec<_> = (1..=count).collect();
            let sizes = ids.iter().map(|&id| (id, (300, 200))).collect();
            let priority: Vec<_> = ids.iter().copied().rev().collect();
            for &id in &ids {
                layout.insert(id, None, Side::Right);
            }
            for (width, height) in [(300, 1656), (1224, 408), (2456, 200)] {
                let area = Area {
                    x: -width,
                    y: -160,
                    width,
                    height,
                };
                assert!(!layout.fits(area, 8, &sizes));
                layout.reconcile(&priority, area, 8, &sizes, None, MAX_TILES);
                assert_eq!(layout.ids(), ids);
                check_layout(&mut layout, area, &sizes);
                let before = layout.clone();
                layout.reconcile(&ids, area, 8, &sizes, Some(1), MAX_TILES);
                assert_eq!(layout, before);
            }
        }
    }

    #[test]
    fn a_full_height_client_moves_aside_only_if_the_ordered_pack_fails() {
        for count in 5..=8 {
            let ids: Vec<_> = (1..=count).collect();
            let mut layout = Tree::default();
            let mut sizes: Sizes = ids.iter().map(|&id| (id, (640, 100))).collect();
            let height = (count as i32 - 1) * 108 - 8;
            let area = Area {
                width: 1000,
                height,
                ..ROOM
            };
            sizes.insert(3, (352, height));
            for &id in &ids {
                layout.insert(id, None, Side::Right);
            }
            layout.reconcile(&ids, area, 8, &sizes, None, MAX_TILES);
            let mut expected = ids;
            expected.remove(2);
            expected.push(3);
            assert_eq!(layout.ids(), expected);
            check_layout(&mut layout, area, &sizes);
        }
    }

    #[test]
    fn an_unchanged_split_keeps_its_manual_ratio_through_a_rebuild() {
        let area = Area {
            width: 1408,
            height: 792,
            ..ROOM
        };
        let sizes = Sizes::from([
            (1, (220, 792)),
            (2, (160, 792)),
            (3, (500, 248)),
            (4, (500, 248)),
            (5, (500, 248)),
        ]);
        let mut layout = tree(2);
        layout.resize(
            1,
            Pulled {
                right: true,
                ..Pulled::default()
            },
            Area { width: 875, ..area },
            area,
            8,
            &sizes,
        );
        for id in 3..=5 {
            layout.insert(id, None, Side::Right);
        }
        assert!(!layout.fits(area, 8, &sizes));
        layout.reconcile(&[5, 4, 3, 2, 1], area, 8, &sizes, None, MAX_TILES);
        assert_eq!(layout.ids(), [1, 2, 3, 4, 5]);
        check_layout(&mut layout, area, &sizes);
        let places = layout.lay(area, 8, &sizes);
        assert_eq!(places[0].1.width * 3, places[1].1.width * 5);
    }

    #[test]
    fn a_missing_pixel_can_leave_a_slot_for_a_smaller_client() {
        let area = Area {
            width: 1656,
            height: 200,
            ..ROOM
        };
        let ids: Vec<_> = (1..=9).collect();
        let mut sizes: Sizes = ids.iter().map(|&id| (id, (200, 200))).collect();
        sizes.insert(8, (201, 200));
        let mut layout = Tree::default();
        layout.reconcile(&ids, area, 8, &sizes, None, usize::MAX);
        assert_eq!(layout.ids().len(), 8);
        assert!(!layout.ids().contains(&8));
        check_layout(&mut layout, area, &sizes);
        let huge = Area {
            width: i32::MAX,
            height: i32::MAX,
            x: 0,
            y: 0,
        };
        sizes
            .values_mut()
            .for_each(|size| *size = (i32::MAX, i32::MAX));
        layout.reconcile(&ids, huge, i32::MAX, &sizes, None, MAX_TILES);
        assert_eq!(layout.ids(), [1]);
    }

    #[test]
    fn a_tall_middle_client_can_move_aside_to_keep_both_wide_neighbours() {
        let area = Area {
            width: 1000,
            height: 900,
            ..ROOM
        };
        let sizes = Sizes::from([(1, (630, 400)), (2, (350, 900)), (3, (630, 400))]);
        let mut layout = Tree::default();
        for id in 1..=3 {
            layout.insert(id, None, Side::Right);
        }
        layout.reconcile(&[1, 2, 3], area, 8, &sizes, None, 4);
        assert_eq!(layout.ids(), [1, 3, 2]);
        check_layout(&mut layout, area, &sizes);
    }

    #[test]
    fn a_rejected_candidate_does_not_consume_a_slot_or_evict_a_higher_priority_window() {
        let area = Area {
            width: 1000,
            height: 900,
            ..ROOM
        };
        let sizes = Sizes::from([
            (1, (600, 900)),
            (2, (550, 900)),
            (3, (320, 410)),
            (4, (320, 410)),
            (5, (320, 410)),
            (6, (1001, 500)),
        ]);
        let mut layout = Tree::default();
        assert!(!layout.add(6, area, 8, &sizes, None));
        assert!(layout.ids().is_empty());
        layout.reconcile(&[6, 1, 2, 1, 3, 4, 5], area, 8, &sizes, Some(2), 4);
        let mut ids = layout.ids();
        ids.sort_unstable();
        assert_eq!(ids, [1, 3, 4]);
        check_layout(&mut layout, area, &sizes);
        layout.reconcile(&[6, 2, 1, 3, 4, 5], area, 8, &sizes, None, 1);
        assert_eq!(layout.ids(), [2]);
        layout.reconcile(&[6], area, 8, &sizes, None, 4);
        assert!(layout.ids().is_empty());
        layout.reconcile(
            &[1, 2, 3, 4, 5, 6, 7, 8, 9],
            ROOM,
            8,
            &Sizes::new(),
            None,
            usize::MAX,
        );
        assert_eq!(layout.ids().len(), MAX_TILES);
        layout.reconcile(&[1, 2], ROOM, 8, &Sizes::new(), None, 0);
        assert!(layout.ids().is_empty());
    }

    #[test]
    fn sums_of_client_minima_cannot_wrap_or_appear_to_fit_at_i32_max() {
        let huge = (i32::MAX, i32::MAX);
        let sizes = Sizes::from([(1, huge), (2, huge), (3, (i32::MIN, i32::MIN))]);
        let area = Area {
            x: 0,
            y: 0,
            width: i32::MAX,
            height: i32::MAX,
        };
        for side in [Side::Right, Side::Bottom] {
            let mut layout = Tree::default();
            layout.insert(1, None, side);
            layout.insert(2, None, side);
            assert!(!layout.fits(area, 8, &sizes));
            layout.reconcile(&[2, 1], area, 8, &sizes, None, 4);
            assert_eq!(layout.ids(), [2]);
            layout.reconcile(&[2, 1, 3], ROOM, 8, &sizes, None, 4);
            assert_eq!(layout.ids(), [3]);
            layout.reconcile(
                &[3],
                Area {
                    width: LEAST - 1,
                    ..ROOM
                },
                8,
                &sizes,
                None,
                4,
            );
            assert!(layout.ids().is_empty());
        }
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
