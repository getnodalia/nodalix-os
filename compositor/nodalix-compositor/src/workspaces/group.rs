// SPDX-License-Identifier: GPL-3.0-or-later
//! Transfer an overview selection as one operation, keeping the desktop in view.

use std::{collections::HashSet, hash::Hash};

use smithay::{
    desktop::{Window, layer_map_for_output},
    reexports::wayland_server::Resource,
    utils::IsAlive,
    wayland::{
        pointer_constraints::with_pointer_constraint, shell::wlr_layer::KeyboardInteractivity,
    },
};

use super::{Parked, Workspaces};
use crate::{State, windows::memory};

impl<T> Workspaces<T> {
    fn can_receive(&self, to: usize) -> bool {
        to != self.active() && to < self.count()
    }
}

/// Read the compositor's stacking order, never the order of the clicks.
/// A stale selection must not silently turn into a smaller transfer.
fn ordered<'a, T: 'a>(
    stack: impl Iterator<Item = &'a T>,
    requested: &[T],
    id: impl Fn(&T) -> usize,
    movable: impl Fn(&T) -> bool,
) -> Option<Vec<&'a T>> {
    if requested.is_empty() {
        return None;
    }
    let mut wanted: HashSet<_> = requested.iter().map(&id).collect();
    if wanted.len() != requested.len() {
        return None;
    }
    let mut group = Vec::with_capacity(wanted.len());
    for window in stack {
        if wanted.remove(&id(window)) {
            if !movable(window) {
                return None;
            }
            group.push(window);
        }
    }
    wanted.is_empty().then_some(group)
}

/// Both ends of every parent-child link must make the same trip. This also
/// handles nested dialogs and a dialog still waiting for its first buffer.
fn families_complete<S: Eq + Hash>(
    selected: &HashSet<S>,
    mut links: impl Iterator<Item = (S, S)>,
) -> bool {
    links.all(|(child, parent)| selected.contains(&child) == selected.contains(&parent))
}

impl State {
    fn overview_group<'a>(&'a self, windows: &[Window], to: usize) -> Option<Vec<&'a Window>> {
        if !self.overview_open()
            || !self.workspaces.can_receive(to)
            || self.lock.locked
            || self.setup_active()
            || self.switcher_open()
            || self.carried.is_some()
            || self.seat.get_keyboard().is_some_and(|k| k.is_grabbed())
            || self.seat.get_pointer().is_some_and(|pointer| {
                pointer.is_grabbed()
                    || pointer.current_focus().is_some_and(|surface| {
                        with_pointer_constraint(&surface, &pointer, |c| {
                            c.is_some_and(|c| c.is_active())
                        })
                    })
            })
            || self.space.outputs().any(|output| {
                layer_map_for_output(output).layers().any(|layer| {
                    layer.cached_state().keyboard_interactivity == KeyboardInteractivity::Exclusive
                })
            })
        {
            return None;
        }
        let group = ordered(self.space.elements(), windows, Window::id, |w| {
            w.alive() && !memory(w, |m| m.installer || m.resize.is_some())
        })?;
        // Wayland object ids include the client and the object's lifetime.
        // Look up each end once, including for large groups of nested dialogs.
        let surfaces: HashSet<_> = group
            .iter()
            .map(|w| Some(w.toplevel()?.wl_surface().id()))
            .collect::<Option<_>>()?;
        let links = self.open_windows().chain(&self.pending).filter_map(|w| {
            let top = w.toplevel()?;
            let parent = top.parent()?;
            Some((top.wl_surface().id(), parent.id()))
        });
        families_complete(&surfaces, links).then_some(group)
    }

    pub(crate) fn can_send_overview_group(&self, windows: &[Window], to: usize) -> bool {
        self.overview_group(windows, to).is_some()
    }

    pub(crate) fn send_overview_group(&mut self, windows: &[Window], to: usize) -> bool {
        // Check again on release and resolve *every* position before the first
        // unmap. The original global coordinates preserve monitor placement.
        let Some(group) = self.overview_group(windows, to) else {
            return false;
        };
        let Some(parked) = group
            .into_iter()
            .map(|w| Some((w.clone(), self.space.element_location(w)?)))
            .collect::<Option<Vec<Parked>>>()
        else {
            return false;
        };
        let refocus = self
            .focused_window()
            .is_none_or(|focus| windows.contains(&focus));
        self.interrupt_swipe();
        for (window, at) in parked {
            window.set_activated(false);
            if let Some(top) = window.toplevel() {
                top.send_pending_configure();
            }
            self.space.unmap_elem(&window);
            self.workspaces.put(to, (window, at));
        }
        // Tidying earlier can remove the destination when it was empty.
        self.tidy_workspaces();
        if refocus {
            self.focus_topmost();
        } else {
            self.queue_redraw();
        }
        self.sync_overview_workspace();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selections_keep_stacking_order_and_reject_stale_duplicate_or_busy_members() {
        let stack = [3, 5, 1, 4];
        let plan = |requested: &[usize]| ordered(stack.iter(), requested, |&id| id, |&id| id != 4);
        assert_eq!(plan(&[1, 3, 5]), Some(vec![&3, &5, &1]));
        assert_eq!(plan(&[5]), Some(vec![&5]));
        for invalid in [&[][..], &[3, 3], &[3, 2], &[1, 4]] {
            assert_eq!(plan(invalid), None);
        }
    }

    #[test]
    fn dialogs_follow_their_parent_or_block_the_entire_group() {
        let links = [(2, 1), (3, 2), (5, 4)];
        let family = HashSet::from([1, 2, 3]);
        assert!(families_complete(&family, links.into_iter()));
        assert!(families_complete(&HashSet::from([6]), links.into_iter()));
        assert!(!families_complete(
            &HashSet::from([1, 2]),
            links.into_iter()
        ));
        assert!(!families_complete(
            &HashSet::from([3, 2]),
            links.into_iter()
        ));
        let pending = [(7, 1)];
        assert!(!families_complete(
            &family,
            links.into_iter().chain(pending)
        ));
    }

    #[test]
    fn matching_protocol_numbers_in_other_clients_do_not_hide_an_unselected_child() {
        let group: HashSet<_> = (0..512).map(|id| (1, id)).collect();
        let links = (1..512).map(|id| ((1, id), (1, id - 1)));
        assert!(families_complete(
            &group,
            links.clone().chain([((2, 4), (2, 3))])
        ));
        assert!(!families_complete(
            &group,
            links.chain([((1, 512), (1, 511))])
        ));
    }

    #[test]
    fn moving_the_entire_stack_keeps_the_source_and_adds_one_empty_destination() {
        let mut spaces = Workspaces::default();
        spaces.tidy(true);
        assert!(spaces.switch(1, vec![(7, -1080)]).is_empty());
        spaces.tidy(true);
        let source = spaces.key();
        let destination = spaces.key_at(2).unwrap();
        assert!(!spaces.can_receive(1));
        assert!(!spaces.can_receive(3));
        assert!(spaces.can_receive(2));
        let stack = [(1, 440), (2, -920)];
        let group = ordered(stack.iter(), &[stack[1], stack[0]], |w| w.0, |_| true).unwrap();
        for &window in group {
            spaces.put(2, window);
        }
        spaces.tidy(false);
        assert_eq!(spaces.key(), source);
        assert_eq!(spaces.previous(), Some(0));
        assert_eq!(spaces.by_key(destination), stack);
        assert_eq!(spaces.get(0), [(7, -1080)]);
        assert_eq!(spaces.count(), 4);
        assert!(spaces.get(3).is_empty());
    }
}
