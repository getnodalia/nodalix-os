// SPDX-License-Identifier: GPL-3.0-or-later
//! Physical borders in logical coordinates, and stable desktop destinations.
use crate::{
    geometry::{self, Area, Snap},
    workspaces::Workspaces,
};

const ENTER: i32 = 8;
const RETAIN: i32 = 24;

/// Return true for a right edge and false for a left edge. Keep the same
/// corner exclusions as normal snapping. Test the seam at the actual pointer
/// height, as neighbours can have different vertical offsets and scales.
pub(super) fn edge(
    screen: Area,
    usable: Area,
    (x, y): (i32, i32),
    holding: Option<bool>,
    occupied: impl FnOnce(i32, i32) -> bool,
) -> Option<bool> {
    let end = screen.x.saturating_add(screen.width);
    if screen.width <= 2 * RETAIN
        || usable.width < 180
        || usable.height < 120
        || x < screen.x
        || x >= end
        || y < screen.y
        || y >= screen.y.saturating_add(screen.height)
    {
        return None;
    }
    let right = x - screen.x >= screen.width / 2;
    let boundary = if right { end - 1 } else { screen.x };
    let band = if holding == Some(right) {
        RETAIN
    } else {
        ENTER
    };
    if x.abs_diff(boundary) >= band as u32
        || !matches!(
            geometry::edge(screen, usable, (boundary, y)),
            Some(Snap::Left | Snap::Right)
        )
    {
        return None;
    }
    let across = boundary.checked_add(if right { 1 } else { -1 })?;
    (!occupied(across, y)).then_some(right)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Route {
    origin: u64,
    neighbour: u64,
    pub target: u64,
    pub right: bool,
}

impl Route {
    pub fn adjacent<T>(desks: &Workspaces<T>, right: bool) -> Option<Self> {
        let index = desks
            .active()
            .checked_add_signed(if right { 1 } else { -1 })?;
        let neighbour = desks.key_at(index)?;
        Some(Self {
            origin: desks.key(),
            neighbour,
            target: neighbour,
            right,
        })
    }

    pub fn overflow(self) -> bool {
        self.target != self.neighbour
    }

    pub fn resolve<T>(self, desks: &Workspaces<T>) -> Option<usize> {
        let adjacent = Self::adjacent(desks, self.right)?;
        if adjacent.origin != self.origin || adjacent.neighbour != self.neighbour {
            return None;
        }
        let index = desks.index_for_key(self.target)?;
        if self.overflow() && (index + 1 != desks.count() || !desks.get(index).is_empty()) {
            return None;
        }
        Some(index)
    }

    /// Try exactly one neighbour and, only if necessary, the unused trailing
    /// desktop. Never put a window into an unrelated occupied workspace.
    pub fn plan<T, P>(
        mut self,
        desks: &Workspaces<T>,
        mut try_at: impl FnMut(usize) -> Option<P>,
    ) -> Option<(Self, P)> {
        let index = self.resolve(desks)?;
        if let Some(plan) = try_at(index) {
            return Some((self, plan));
        }
        let free = desks.count().checked_sub(1)?;
        if free == index || free == desks.active() || !desks.get(free).is_empty() {
            return None;
        }
        self.target = desks.key_at(free)?;
        Some((self, try_at(free)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SCREEN: Area = Area {
        x: -1600,
        y: -200,
        width: 1600,
        height: 1000,
    };
    const WORK: Area = Area {
        x: -1600,
        y: -160,
        width: 1600,
        height: 880,
    };

    #[test]
    fn quick_snap_corners_and_real_screen_seams_are_not_desktop_targets() {
        let at = |x, y| edge(SCREEN, WORK, (x, y), None, |x, y| x == 0 && y >= 300);
        assert_eq!(at(-1, 200), Some(true));
        assert_eq!(at(-1, 300), None);
        assert_eq!(at(-1600, 301), Some(false));
        for y in [-201, -190, -20, 600, 799, 800] {
            assert_eq!(at(-1, y), None);
            assert_eq!(at(-1600, y), None);
        }
        assert_eq!(at(-1601, 201), None);
        assert_eq!(at(0, 201), None);
    }

    #[test]
    fn a_small_tremor_keeps_the_timer_but_moving_away_disarms_it() {
        let at = |x, held| edge(SCREEN, WORK, (x, 240), held, |_, _| false);
        assert_eq!(at(-8, None), Some(true));
        assert_eq!(at(-9, None), None);
        assert_eq!(at(-24, Some(true)), Some(true));
        assert_eq!(at(-25, Some(true)), None);
        assert_eq!(at(-1590, Some(true)), None);
        assert_eq!(at(-1590, Some(false)), Some(false));
    }

    #[test]
    fn only_a_full_neighbour_may_redirect_to_the_unused_last_desktop() {
        let mut desks = Workspaces::default();
        desks.tidy(true);
        assert_eq!(Route::adjacent(&desks, false), None);
        desks.put(1, 10);
        desks.tidy(true);
        let route = Route::adjacent(&desks, true).unwrap();
        let (normal, id) = route.plan(&desks, Some).unwrap();
        assert_eq!(id, 1);
        assert!(!normal.overflow());
        let (other, id) = route.plan(&desks, |i| (i != 1).then_some(i)).unwrap();
        assert_eq!(id, 2);
        assert!(other.overflow());
        assert_eq!(other.resolve(&desks), Some(2));
        desks.put(2, 20);
        assert_eq!(other.resolve(&desks), None);
        assert_eq!(route.plan(&desks, |i| (i != 1).then_some(i)), None);
    }

    #[test]
    fn removing_or_replacing_the_neighbour_never_redirects_a_drop() {
        let mut desks = Workspaces::default();
        desks.tidy(true);
        desks.put(1, 10);
        desks.tidy(true);
        let right = Route::adjacent(&desks, true).unwrap();
        desks.retain(|_| false);
        desks.tidy(true);
        assert_eq!(right.resolve(&desks), None);
        let next = Route::adjacent(&desks, true).unwrap();
        assert_ne!(right, next);
        desks.switch(1, vec![1]);
        assert_eq!(next.resolve(&desks), None);
        assert!(Route::adjacent(&desks, true).is_none());
        let left = Route::adjacent(&desks, false).unwrap();
        assert_eq!(left.plan(&desks, |_| None::<()>), None);
    }
}
