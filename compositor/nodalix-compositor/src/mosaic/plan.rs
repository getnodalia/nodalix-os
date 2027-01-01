// SPDX-License-Identifier: GPL-3.0-or-later
//! Readable window sizes and stable automatic layouts, per output and workspace.

use super::{Limits, MOST};
use crate::{
    geometry::{Area, GAP},
    tiling::{Drop, Id, Side, Sizes, Tree},
};

/// Wayland knows about surface sizes, not the tabs or toolbars inside them.
/// Use the original floating size, never the last assigned tile. Large editors
/// keep room for controls, while compact windows can share a smaller display.
/// A fixed or capped utility that could not fill a whole tile stays floating.
pub(super) fn minimum(bounds: Limits, original: (i32, i32), area: Area) -> Option<(i32, i32)> {
    if !bounds.fits(area) {
        return None;
    }
    let width = (original.0.saturating_mul(2) / 3).clamp(320, 640);
    let height = (original.1 / 2).clamp(240, 360);
    let min = (bounds.min.0.max(width), bounds.min.1.max(height));
    (min.0 <= area.width && min.1 <= area.height).then_some(min)
}

#[derive(Default, Debug)]
pub(super) struct Group {
    pub tree: Tree,
    pub places: Vec<(Id, Area)>,
    pub area: Option<Area>,
    sizes: Sizes,
    scratch: Vec<(Id, (i32, i32))>,
}

impl Group {
    pub fn from_tree(tree: Tree) -> Self {
        Self {
            tree,
            ..Self::default()
        }
    }

    pub fn swap(&mut self, first: Id, second: Id) -> bool {
        let Some(area) = self.area else {
            return false;
        };
        if first == second
            || ![first, second]
                .iter()
                .all(|wanted| self.places.iter().any(|(id, _)| id == wanted))
        {
            return false;
        }
        let mut next = self.tree.clone();
        next.move_to(
            first,
            Drop {
                target: Some(second),
                side: Side::Center,
            },
        );
        if !next.fits(area, GAP, &self.sizes) {
            return false;
        }
        self.tree = next;
        self.area = None;
        true
    }

    /// Check membership without sorting or allocating on every event. Raising
    /// a window changes stacking order, not membership or user-adjusted ratios.
    pub fn update(
        &mut self,
        area: Area,
        candidates: impl Iterator<Item = (Id, (i32, i32))>,
        used: Option<Id>,
    ) -> bool {
        self.scratch.clear();
        self.scratch.extend(candidates);
        if self.area == Some(area)
            && self.sizes.len() == self.scratch.len()
            && self
                .scratch
                .iter()
                .all(|(id, size)| self.sizes.get(id) == Some(size))
        {
            return false;
        }
        let existing = self.tree.ids();
        self.scratch
            .sort_unstable_by_key(|(id, _)| (!existing.contains(id), *id));
        self.sizes.clear();
        self.sizes.extend(self.scratch.iter().copied());
        let priority: Vec<_> = self.scratch.iter().map(|(id, _)| *id).collect();
        self.tree
            .reconcile(&priority, area, GAP, &self.sizes, used, MOST);
        self.places = self.tree.lay(area, GAP, &self.sizes);
        self.area = Some(area);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const DESK: Area = Area {
        x: 8,
        y: 40,
        width: 1264,
        height: 664,
    };

    #[test]
    fn large_editors_keep_their_controls_and_compact_tools_keep_their_slot() {
        let any = Limits::default();
        assert_eq!(minimum(any, (1260, 900), DESK), Some((640, 360)));
        assert_eq!(minimum(any, (380, 620), DESK), Some((320, 310)));
        let capped = Limits {
            min: (380, 100),
            max: (500, 0),
        };
        assert_eq!(minimum(capped, (400, 400), DESK), None);
        let huge = Limits {
            min: (i32::MAX, 1),
            max: (0, 0),
        };
        assert_eq!(minimum(huge, (1, 1), DESK), None);
        let monitor = Limits {
            min: (800, 540),
            max: (0, 0),
        };
        assert_eq!(minimum(monitor, (900, 600), DESK), Some((800, 540)));
    }

    #[test]
    fn focus_and_stacking_changes_do_not_replan_an_unchanged_desktop() {
        let mut group = Group::default();
        let clients = [(1, (800, 540)), (2, (320, 310))];
        assert!(group.update(DESK, clients.into_iter(), Some(1)));
        assert_eq!(group.places.len(), 2);
        let first = group.places.clone();
        assert!(!group.update(DESK, clients.into_iter().rev(), Some(2)));
        assert_eq!(group.places, first);
        let resized = [(1, (960, 540)), (2, (320, 310))];
        assert!(group.update(DESK, resized.into_iter(), None));
        assert_eq!(group.places.len(), 1);
        assert_eq!(group.places[0], (1, DESK));
        let larger = Area {
            width: 1680,
            ..DESK
        };
        assert!(group.update(larger, resized.into_iter(), None));
        assert_eq!(group.places.len(), 2);
    }

    #[test]
    fn two_wide_documents_float_when_neither_axis_leaves_room_for_both() {
        let mut group = Group::default();
        let clients = [(1, (640, 360)), (2, (640, 360))];
        group.update(DESK, clients.into_iter(), Some(1));
        assert_eq!(group.places, vec![(1, DESK)]);
        assert!(!group.update(DESK, clients.into_iter().rev(), Some(2)));
        let portrait = Area {
            width: 800,
            height: 1040,
            ..DESK
        };
        group.update(portrait, clients.into_iter(), Some(1));
        assert_eq!(group.places.len(), 2);
        assert!(
            group
                .places
                .iter()
                .all(|(_, p)| p.width == 800 && p.height >= 360)
        );
    }

    #[test]
    fn a_keyboard_swap_keeps_focus_identity_and_recomputes_each_size_limit() {
        let mut group = Group::default();
        let clients = [(1, (800, 540)), (2, (320, 310))];
        group.update(DESK, clients.into_iter(), None);
        assert!(!group.swap(1, 3));
        assert!(group.swap(1, 2));
        assert!(group.update(DESK, clients.into_iter(), Some(1)));
        assert_eq!(group.places[0].0, 2);
        assert_eq!(group.places[1].0, 1);
        assert!(group.places[1].1.width >= 800);
    }
}
