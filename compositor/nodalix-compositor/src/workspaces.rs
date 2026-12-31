// SPDX-License-Identifier: GPL-3.0-or-later
//! Workspaces as Nodalix has them today: as many as are in use, plus an empty one at the end.

use smithay::{
    backend::input::InputTime,
    desktop::Window,
    utils::{Logical, Point, SERIAL_COUNTER},
};

use crate::State;

mod group;
mod indicator;
pub use indicator::Indicator;

/// A window that is not on screen, and where it was.
pub type Parked = (Window, Point<i32, Logical>);

/// The workspaces in order. The one on screen keeps its windows in the compositor's space, so
/// its list here is empty.
pub struct Workspaces<T> {
    list: Vec<Vec<T>>,
    /// A name for each, which stays with it when the ones before it go.
    keys: Vec<u64>,
    named: u64,
    active: usize,
    /// Stable key, never a slot that another workspace can inherit.
    previous: Option<u64>,
    /// Moving the last window must still leave a desktop to return to.
    keep_previous: bool,
}

impl<T> Default for Workspaces<T> {
    fn default() -> Self {
        Self {
            list: vec![Vec::new()],
            keys: vec![0],
            named: 0,
            active: 0,
            previous: None,
            keep_previous: false,
        }
    }
}

impl<T> Workspaces<T> {
    pub fn active(&self) -> usize {
        self.active
    }

    pub fn key_at(&self, index: usize) -> Option<u64> {
        self.keys.get(index).copied()
    }

    pub fn previous(&self) -> Option<usize> {
        self.previous.and_then(|key| self.index_for_key(key))
    }

    /// The name of the one on screen.
    pub fn key(&self) -> u64 {
        self.keys[self.active]
    }

    /// Workspace indices may change while a slide is in flight.
    pub fn by_key(&self, key: u64) -> &[T] {
        self.index_for_key(key).map_or(&[], |index| self.get(index))
    }

    pub fn index_for_key(&self, key: u64) -> Option<usize> {
        self.keys.iter().position(|&id| id == key)
    }

    fn add(&mut self) {
        self.named += 1;
        self.list.push(Vec::new());
        self.keys.push(self.named);
    }

    pub fn count(&self) -> usize {
        self.list.len()
    }

    /// Puts something on a workspace that is not on screen.
    pub fn put(&mut self, to: usize, item: T) {
        if to != self.active
            && let Some(workspace) = self.list.get_mut(to)
        {
            workspace.push(item);
        }
    }

    /// What one workspace holds off screen; nothing for the one on screen.
    pub fn get(&self, index: usize) -> &[T] {
        self.list.get(index).map_or(&[], Vec::as_slice)
    }

    /// What is off screen, workspace by workspace, each from the bottom to the top.
    pub fn parked(&self) -> impl Iterator<Item = &T> {
        self.list.iter().flatten()
    }

    /// Rehome off-screen windows without changing workspace or stacking order.
    pub fn parked_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.list.iter_mut().flatten()
    }

    /// The workspace that holds the first parked item `wanted` picks.
    pub fn index_of(&self, wanted: impl Fn(&T) -> bool) -> Option<usize> {
        self.list
            .iter()
            .position(|workspace| workspace.iter().any(&wanted))
    }

    /// Take one item without switching desktops or disturbing its neighbours.
    pub fn take_parked(&mut self, from: usize, wanted: impl Fn(&T) -> bool) -> Option<T> {
        let parked = self.list.get_mut(from)?;
        let slot = parked.iter().position(wanted)?;
        Some(parked.remove(slot))
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&T) -> bool) {
        for workspace in &mut self.list {
            workspace.retain(&mut keep);
        }
    }

    /// Goes to workspace `to`, leaving `shown` in the current one, and returns what was in the
    /// new one. An index that does not exist changes nothing.
    pub fn switch(&mut self, to: usize, shown: Vec<T>) -> Vec<T> {
        if to == self.active || to >= self.list.len() {
            return shown;
        }
        self.keep_previous = false;
        self.previous = Some(self.key());
        self.list[self.active] = shown;
        self.active = to;
        std::mem::take(&mut self.list[to])
    }

    /// Keep a return path even when moving the only window into the empty
    /// desktop. The next ordinary switch releases the old, vacant slot.
    fn transfer(&mut self, to: usize, shown: Vec<T>) -> Vec<T> {
        let keep = shown.is_empty() && to != self.active && to < self.count();
        let other = self.switch(to, shown);
        self.keep_previous = keep;
        other
    }

    /// The number that will be displayed after a previous temporary blank
    /// before the destination is collected during this switch.
    pub fn destination_number(&self, index: usize) -> usize {
        let collapses = self.keep_previous
            && self
                .previous()
                .is_some_and(|i| i < index && self.list[i].is_empty());
        index + 1 - usize::from(collapses)
    }

    /// Drops the empty workspaces in between and keeps one empty at the end. `shown` says
    /// whether the one on screen has windows.
    pub fn tidy(&mut self, shown: bool) {
        let mut index = 0;
        while index + 1 < self.list.len() {
            let returning = self.keep_previous && self.previous == Some(self.keys[index]);
            if index != self.active && self.list[index].is_empty() && !returning {
                self.list.remove(index);
                self.keys.remove(index);
                if index < self.active {
                    self.active -= 1;
                }
            } else {
                index += 1;
            }
        }
        let last = self.list.len() - 1;
        if last == self.active {
            if shown {
                self.add();
            }
        } else if !self.list[last].is_empty() {
            self.add();
        } else if !shown && self.active + 1 == last {
            // The one on screen has just emptied: it becomes the empty one at the end.
            self.list.pop();
            self.keys.pop();
        }
    }
}

impl State {
    /// Takes every window off the screen, keeping their places and their order.
    fn take_shown(&mut self) -> Vec<Parked> {
        let shown: Vec<Parked> = self
            .space
            .elements()
            .map(|window| {
                let at = self.space.element_location(window).unwrap_or_default();
                (window.clone(), at)
            })
            .collect();
        for (window, _) in &shown {
            window.set_activated(false);
            if let Some(toplevel) = window.toplevel() {
                toplevel.send_pending_configure();
            }
            self.space.unmap_elem(window);
        }
        shown
    }

    /// A drag in progress would put its window back on the workspace it left.
    fn release_workspace_grab(&mut self) {
        if let Some(pointer) = self.seat.get_pointer()
            && pointer.is_grabbed()
        {
            pointer.unset_grab(self, SERIAL_COUNTER.next_serial(), InputTime::now());
        }
    }

    /// Shows another workspace, taking `carried` there on top if there is one.
    fn show_workspace(&mut self, to: usize, carried: Option<Parked>) {
        self.interrupt_swipe();
        self.release_workspace_grab();
        let shown = self.take_shown();
        let next = if carried.is_some() {
            self.workspaces.transfer(to, shown)
        } else {
            self.workspaces.switch(to, shown)
        };
        for (window, at) in next.into_iter().chain(carried) {
            self.space.map_element(window, at, false);
        }
        self.tidy_workspaces();
        for output in self.space.outputs().cloned().collect::<Vec<_>>() {
            self.fit_snapped(&output);
        }
        for window in self.space.elements() {
            self.refresh_window_scale(window);
        }
        self.focus_topmost();
        self.indicate_workspace(false);
        self.sync_overview_workspace();
        self.queue_redraw();
    }

    pub fn switch_workspace(&mut self, to: usize) {
        if self.setup_active() {
            return;
        }
        if to != self.workspaces.active() && to < self.workspaces.count() {
            self.animations.slide(
                to > self.workspaces.active(),
                self.workspaces.key(),
                self.workspaces.keys[to],
            );
            self.show_workspace(to, None);
        }
    }

    /// Takes a window on screen to another workspace, and goes with it.
    pub fn move_to_workspace(&mut self, window: &Window, to: usize) {
        if self.setup_active() {
            return;
        }
        if to == self.workspaces.active() || to >= self.workspaces.count() {
            return;
        }
        let Some(at) = self.space.element_location(window) else {
            return;
        };
        self.animations.slide(
            to > self.workspaces.active(),
            self.workspaces.key(),
            self.workspaces.keys[to],
        );
        self.space.unmap_elem(window);
        self.show_workspace(to, Some((window.clone(), at)));
    }

    /// Sends a window on screen to another workspace, staying on this one.
    pub fn send_to_workspace(&mut self, window: &Window, to: usize) {
        if self.setup_active() {
            return;
        }
        if to == self.workspaces.active() || to >= self.workspaces.count() {
            return;
        }
        let Some(at) = self.space.element_location(window) else {
            return;
        };
        self.release_workspace_grab();
        window.set_activated(false);
        if let Some(toplevel) = window.toplevel() {
            toplevel.send_pending_configure();
        }
        self.space.unmap_elem(window);
        self.workspaces.put(to, (window.clone(), at));
        self.tidy_workspaces();
        self.focus_topmost();
        self.sync_overview_workspace();
        self.queue_redraw();
    }

    pub fn tidy_workspaces(&mut self) {
        let shown = self.space.elements().next().is_some();
        self.workspaces.tidy(shown);
        if !self.swipe.valid(&self.workspaces) {
            self.interrupt_swipe();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_brings_an_empty_workspace_after_it() {
        let mut spaces = Workspaces::<u8>::default();
        spaces.tidy(false);
        assert_eq!(spaces.count(), 1);
        spaces.tidy(true);
        assert_eq!((spaces.active(), spaces.count()), (0, 2));
    }

    #[test]
    fn rehoming_parked_windows_preserves_keys_and_order() {
        let mut spaces = Workspaces::default();
        spaces.tidy(true);
        let first = spaces.key();
        assert!(spaces.switch(1, vec![1, 2]).is_empty());
        spaces.tidy(true);
        let second = spaces.key();
        assert!(spaces.switch(2, vec![3]).is_empty());
        for item in spaces.parked_mut() {
            *item += 10;
        }
        assert_eq!(spaces.by_key(first), &[11, 12]);
        assert_eq!(spaces.by_key(second), &[13]);
        assert_eq!(spaces.active(), 2);
    }

    #[test]
    fn bringing_a_window_preserves_the_active_desktop_and_the_remaining_stack() {
        let mut spaces = Workspaces::default();
        spaces.tidy(true);
        spaces.switch(1, vec![1, 2, 3]);
        spaces.tidy(true);
        spaces.switch(2, vec![4]);
        let current = spaces.key();
        assert_eq!(spaces.take_parked(0, |w| *w == 2), Some(2));
        assert_eq!(spaces.take_parked(0, |w| *w == 2), None);
        assert_eq!(spaces.take_parked(0, |w| *w == 4), None);
        assert_eq!(spaces.take_parked(2, |_| true), None);
        assert_eq!(spaces.take_parked(99, |_| true), None);
        assert_eq!(spaces.previous(), Some(1));
        assert_eq!(spaces.take_parked(1, |w| *w == 4), Some(4));
        spaces.tidy(true);
        assert_eq!(spaces.key(), current);
        assert_eq!((spaces.active(), spaces.count()), (1, 3));
        assert_eq!(spaces.previous(), None);
        assert_eq!(spaces.get(0), &[1, 3]);
        assert!(spaces.get(2).is_empty());
    }

    #[test]
    fn switching_leaves_the_windows_behind_and_finds_them_again() {
        let mut spaces = Workspaces::default();
        spaces.tidy(true);
        assert!(spaces.switch(1, vec![1, 2]).is_empty());
        assert_eq!(spaces.index_of(|n| *n == 2), Some(0));
        assert_eq!(spaces.switch(0, Vec::new()), [1, 2]);
        assert_eq!(spaces.parked().count(), 0);
    }

    #[test]
    fn an_empty_workspace_in_between_goes_away_once_left() {
        let mut spaces = Workspaces::default();
        spaces.tidy(true);
        spaces.switch(1, vec![1]);
        spaces.tidy(true);
        spaces.switch(2, vec![2]);
        spaces.tidy(true);
        assert_eq!(spaces.count(), 4);
        // Back to the second one, which then loses its only window.
        let second = spaces.switch(1, vec![3]);
        assert_eq!(second, [2]);
        spaces.tidy(false);
        assert_eq!((spaces.active(), spaces.count()), (1, 4));
        let third = spaces.switch(2, Vec::new());
        assert_eq!(third, [3]);
        spaces.tidy(true);
        assert_eq!((spaces.active(), spaces.count()), (1, 3));
    }

    #[test]
    fn closing_the_last_window_leaves_a_single_empty_one_after() {
        let mut spaces = Workspaces::default();
        spaces.tidy(true);
        spaces.switch(1, vec![1]);
        spaces.tidy(true);
        assert_eq!(spaces.count(), 3);
        spaces.tidy(false);
        assert_eq!((spaces.active(), spaces.count()), (1, 2));
    }

    #[test]
    fn something_sent_to_the_empty_workspace_brings_another_after_it() {
        let mut spaces = Workspaces::default();
        spaces.tidy(true);
        spaces.put(1, 7);
        spaces.tidy(true);
        assert_eq!((spaces.active(), spaces.count()), (0, 3));
        assert_eq!(spaces.get(1), [7]);
    }

    #[test]
    fn a_workspace_keeps_its_name_when_one_before_it_goes() {
        let mut spaces = Workspaces::<u8>::default();
        spaces.tidy(true);
        spaces.switch(1, vec![1]);
        spaces.tidy(true);
        let second = spaces.key();
        // The first loses its window while away from it.
        spaces.retain(|item| *item != 1);
        spaces.tidy(true);
        assert_eq!((spaces.active(), spaces.key()), (0, second));
        assert!(spaces.by_key(0).is_empty());
        spaces.switch(1, vec![2]);
        assert_eq!(spaces.by_key(second), &[2]);
    }

    #[test]
    fn a_workspace_that_does_not_exist_is_not_entered() {
        let mut spaces = Workspaces::default();
        assert_eq!(spaces.switch(5, vec![1]), [1]);
        assert_eq!(spaces.active(), 0);
    }

    #[test]
    fn going_back_toggles_with_the_empty_workspace_and_ignores_no_ops() {
        let mut spaces = Workspaces::default();
        assert_eq!(spaces.previous(), None);
        spaces.tidy(true);
        assert!(spaces.switch(1, vec![1]).is_empty());
        spaces.tidy(false);
        assert_eq!(spaces.previous(), Some(0));
        spaces.switch(1, vec![]);
        spaces.switch(8, vec![]);
        assert_eq!(spaces.count(), 2);
        assert_eq!(spaces.switch(spaces.previous().unwrap(), vec![]), [1]);
        spaces.tidy(true);
        assert_eq!(spaces.previous(), Some(1));
        assert!(
            spaces
                .switch(spaces.previous().unwrap(), vec![1])
                .is_empty()
        );
        assert_eq!(spaces.active(), 1);
    }

    #[test]
    fn previous_tracks_the_same_workspace_after_renumbering_and_expires_on_removal() {
        let mut spaces = Workspaces::default();
        spaces.tidy(true);
        spaces.switch(1, vec![1]);
        spaces.tidy(true);
        spaces.switch(2, vec![2]);
        spaces.tidy(true);
        assert_eq!(spaces.previous(), Some(1));
        spaces.retain(|&item| item != 1);
        spaces.tidy(true);
        assert_eq!(spaces.previous(), Some(0));
        assert_eq!(spaces.get(spaces.previous().unwrap()), [2]);
        // The vacant slot now belongs to another workspace.
        spaces.retain(|&item| item != 2);
        spaces.tidy(true);
        assert_eq!(spaces.active(), 0);
        assert_eq!(spaces.previous(), None);
    }

    #[test]
    fn sending_to_a_number_never_switches_or_changes_history() {
        let mut spaces = Workspaces::default();
        spaces.tidy(true);
        spaces.switch(1, vec![1]);
        spaces.tidy(true);
        let key = spaces.key();
        spaces.put(8, 8);
        spaces.put(1, 1);
        assert_eq!(spaces.parked().copied().collect::<Vec<_>>(), [1]);
        spaces.put(2, 2);
        spaces.tidy(true);
        assert_eq!(spaces.count(), 4);
        assert_eq!(spaces.key(), key);
        assert_eq!(spaces.previous(), Some(0));
        assert_eq!(spaces.get(2), [2]);
    }

    #[test]
    fn transferring_the_last_window_keeps_a_real_return_path_until_navigation() {
        let mut desks = Workspaces::<u32>::default();
        desks.tidy(true);
        let home = desks.key();
        let first = desks.key_at(1).unwrap();
        desks.transfer(1, vec![]);
        desks.tidy(true);
        assert_eq!(desks.previous(), Some(0));
        assert_eq!(desks.count(), 3);
        assert_eq!(desks.key_at(0), Some(home));
        assert_eq!(desks.key(), first);
        assert_eq!(desks.destination_number(0), 1);
        assert_eq!(desks.destination_number(2), 2);
        // Another transfer must not leave a trail of empty workspaces.
        desks.transfer(2, vec![]);
        desks.tidy(true);
        assert_eq!(desks.count(), 3);
        assert_eq!(desks.active(), 1);
        assert_eq!(desks.key_at(0), Some(first));
        desks.switch(desks.previous().unwrap(), vec![12]);
        desks.tidy(false);
        assert_eq!(desks.key(), first);
        assert_eq!(desks.get(1), &[12]);
        desks.switch(1, vec![]);
        desks.tidy(true);
        assert_eq!(desks.count(), 2);
        assert_eq!(desks.active(), 0);
    }
}
