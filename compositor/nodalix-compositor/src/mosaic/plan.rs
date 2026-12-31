// SPDX-License-Identifier: GPL-3.0-or-later
//! Readable window sizes and stable automatic layouts, per output and workspace.

use std::collections::HashMap;

use super::{Limits, MOST};
use crate::{
    geometry::{Area, GAP},
    tiling::{Drop, Id, Side, Sizes, Tree},
};

type Size = (i32, i32);

/// The compositor never infers tab counts from titles. Keep room for controls
/// based on the original floating size, with a second, more compact allowance
/// when that is enough to keep another surface on screen. Both respect xdg.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Space {
    preferred: Size,
    pub compact: Size,
}

pub(super) fn space(bounds: Limits, original: Size, area: Area) -> Option<Space> {
    if !bounds.fits(area) {
        return None;
    }
    let width = (original.0.saturating_mul(2) / 3).clamp(320, 640);
    let height = (original.1 / 2).clamp(240, 360);
    let preferred = (bounds.min.0.max(width), bounds.min.1.max(height));
    let compact = (
        bounds.min.0.max(width.min(480)),
        bounds.min.1.max(height.min(288)),
    );
    (compact.0 <= area.width && compact.1 <= area.height).then_some(Space { preferred, compact })
}

#[derive(Default, Debug)]
pub(super) struct Group {
    pub tree: Tree,
    pub places: Vec<(Id, Area)>,
    pub area: Option<Area>,
    prepared: bool,
    sizes: Sizes,
    requests: HashMap<Id, Space>,
    scratch: Vec<(Id, Space)>,
}

impl Group {
    pub fn from_tree(tree: Tree) -> Self {
        Self {
            tree,
            ..Self::default()
        }
    }

    /// Rehearse a first map with the same planner as reflow. Never evict
    /// another tiled window to make the new one appear to fit.
    pub fn prepare(
        &self,
        area: Area,
        current: impl Iterator<Item = (Id, Space)>,
        incoming: (Id, Space),
        used: Option<Id>,
    ) -> Option<Self> {
        let mut trial = Self::from_tree(self.tree.clone());
        trial.fit(area, current.chain(std::iter::once(incoming)), used);
        let has = |id| trial.places.iter().any(|(own, _)| *own == id);
        if !has(incoming.0)
            || self
                .tree
                .ids()
                .into_iter()
                .any(|id| trial.requests.contains_key(&id) && !has(id))
        {
            return None;
        }
        // The map and the next event loop share this plan. Recheck the
        // signature first, since more surfaces may have committed meanwhile.
        trial.prepared = true;
        Some(trial)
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
    pub fn fit(
        &mut self,
        area: Area,
        candidates: impl Iterator<Item = (Id, Space)>,
        used: Option<Id>,
    ) -> bool {
        let prepared = std::mem::take(&mut self.prepared);
        self.scratch.clear();
        self.scratch.extend(candidates);
        if self.area == Some(area)
            && self.requests.len() == self.scratch.len()
            && self
                .scratch
                .iter()
                .all(|(id, size)| self.requests.get(id) == Some(size))
        {
            return prepared;
        }
        let existing = self.tree.ids();
        self.scratch
            .sort_unstable_by_key(|(id, _)| (!existing.contains(id), *id));
        self.requests.clear();
        self.requests.extend(self.scratch.iter().copied());
        self.sizes.clear();
        self.sizes
            .extend(self.scratch.iter().map(|(id, size)| (*id, size.preferred)));
        let priority: Vec<_> = self.scratch.iter().map(|(id, _)| *id).collect();
        let mut roomy = self.tree.clone();
        roomy.reconcile(&priority, area, GAP, &self.sizes, used, MOST);
        let admitted = roomy.ids();
        if admitted.len() < priority.len().min(MOST)
            && self.requests.values().any(|s| s.preferred != s.compact)
        {
            let compact: Sizes = self
                .scratch
                .iter()
                .map(|(id, size)| (*id, size.compact))
                .collect();
            // Start from the user's splits again, not from a failed partial tree.
            self.tree
                .reconcile(&priority, area, GAP, &compact, used, MOST);
            let tighter = self.tree.ids();
            let keeps_more = tighter.len() > admitted.len();
            // A growing minimum may also require compact mode merely to keep
            // the previous occupants, even at the same total window count.
            let preserves = existing
                .iter()
                .any(|id| tighter.contains(id) && !admitted.contains(id));
            if keeps_more || preserves {
                self.sizes = compact;
            } else {
                self.tree = roomy;
            }
        } else {
            self.tree = roomy;
        }
        self.places = self.tree.lay(area, GAP, &self.sizes);
        self.area = Some(area);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn minimum(bounds: Limits, original: Size, area: Area) -> Option<Size> {
        space(bounds, original, area).map(|s| s.preferred)
    }

    impl Group {
        fn admits(
            &self,
            area: Area,
            current: impl Iterator<Item = (Id, Space)>,
            incoming: (Id, Space),
            used: Option<Id>,
        ) -> bool {
            self.prepare(area, current, incoming, used).is_some()
        }

        fn update(
            &mut self,
            area: Area,
            clients: impl Iterator<Item = (Id, Size)>,
            used: Option<Id>,
        ) -> bool {
            self.fit(
                area,
                clients.map(|(id, preferred)| {
                    (
                        id,
                        Space {
                            preferred,
                            compact: preferred,
                        },
                    )
                }),
                used,
            )
        }
    }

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

    #[test]
    fn large_documents_reflow_before_using_another_desktop() {
        let editor = space(Limits::default(), (1320, 900), DESK).unwrap();
        let mut group = Group::default();
        for n in 1..=4 {
            let clients = (1..n).map(|id| (id, editor));
            assert!(group.admits(DESK, clients.clone(), (n, editor), None));
            group.fit(DESK, clients.chain([(n, editor)]), None);
            assert_eq!(group.places.len(), n as usize);
            assert!(
                group
                    .places
                    .iter()
                    .all(|(_, a)| a.width >= 480 && a.height >= 288)
            );
        }
        let clients = (1..=4).map(|id| (id, editor));
        assert!(!group.fit(DESK, clients.clone().rev(), Some(2)));
        let before = group.places.clone();
        assert!(!group.admits(DESK, clients.clone(), (5, editor), None));
        assert_eq!(group.places, before);
        let wide = Area {
            width: 1920,
            height: 1010,
            ..DESK
        };
        assert!(group.admits(wide, clients.clone(), (5, editor), None));
        group.fit(wide, clients, None);
        assert!(group.sizes.values().all(|size| *size == editor.preferred));
    }

    #[test]
    fn a_changed_client_minimum_invalidates_the_cache_and_can_force_a_new_row() {
        let editor = space(Limits::default(), (1200, 900), DESK).unwrap();
        let mut group = Group::default();
        group.fit(DESK, [(1, editor), (2, editor)].into_iter(), None);
        let tall = space(
            Limits {
                min: (850, 330),
                max: (0, 0),
            },
            (1200, 900),
            DESK,
        )
        .unwrap();
        let clients = [(1, tall), (2, editor)];
        assert!(group.fit(DESK, clients.into_iter(), None));
        assert_eq!(group.places.len(), 2);
        assert!(group.places.iter().all(|(_, a)| a.width == DESK.width));
        assert!(group.places[0].1.height >= 330);
        assert!(!group.admits(DESK, clients.into_iter(), (3, tall), Some(2)));
    }

    #[test]
    fn prepared_first_maps_apply_once_and_do_not_steal_an_existing_slot() {
        let editor = space(Limits::default(), (1200, 900), DESK).unwrap();
        let mut group = Group::default();
        for n in 1..=4 {
            group = group
                .prepare(DESK, (1..n).map(|id| (id, editor)), (n, editor), None)
                .unwrap();
        }
        let clients = (1..=4).map(|id| (id, editor));
        assert!(group.fit(DESK, clients.clone().rev(), Some(4)));
        assert!(!group.fit(DESK, clients.clone(), None));
        assert!(group.prepare(DESK, clients, (5, editor), None).is_none());
        assert_eq!(group.places.len(), 4);
    }
}
