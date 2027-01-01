// SPDX-License-Identifier: GPL-3.0-or-later
//! Bring one window into the current desktop without visiting the source.

use nodalia_theme::motion;
use smithay::{
    desktop::{Window, layer_map_for_output},
    utils::IsAlive,
    wayland::shell::wlr_layer::KeyboardInteractivity,
};

use crate::{State, windows::memory};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Origin {
    Here(usize),
    Parked(usize),
    // A minimised window can outlive its original desktop.
    Minimized(Option<usize>),
}

impl Origin {
    fn caption(self, position: Option<(usize, usize)>, width: f64, bring: bool) -> String {
        let index = match self {
            Self::Here(index) | Self::Parked(index) => Some(index),
            Self::Minimized(index) => index,
        };
        let counter = position.map_or_else(String::new, |(at, count)| format!("{at}/{count}"));
        let room = width - if counter.is_empty() { 0.0 } else { 80.0 };
        let hint = bring && matches!(self, Self::Parked(_)) && room >= 135.0;
        let full_label = if hint { 200.0 } else { 110.0 };
        let desktop = match index {
            Some(i) if room >= full_label => format!("Escritorio {}", i + 1),
            Some(i) => format!("E{}", i + 1),
            None => "Minimizada".to_owned(),
        };
        let mut line = if counter.is_empty() {
            desktop
        } else if room < 32.0 {
            return counter;
        } else {
            format!("{counter}  ·  {desktop}")
        };
        if hint {
            line.push_str("  ·  Mayús+Intro");
            if room >= 300.0 {
                line.push_str(" para traer aquí");
            }
        } else if room >= 200.0 && matches!(self, Self::Minimized(Some(_))) {
            line.push_str("  ·  Minimizada");
        }
        line
    }
}

fn independent<T: PartialEq>(
    surface: &T,
    parent: Option<T>,
    mut parents: impl Iterator<Item = T>,
) -> bool {
    parent.is_none() && !parents.any(|other| &other == surface)
}

impl State {
    fn switcher_origin(&self, window: &Window) -> Option<Origin> {
        if self.space.element_location(window).is_some() {
            Some(Origin::Here(self.workspaces.active()))
        } else if let Some(index) = self.workspaces.index_of(|(w, _)| w == window) {
            Some(Origin::Parked(index))
        } else if self.minimized.iter().any(|(w, _)| w == window) {
            let key = memory(window, |m| m.minimized_on);
            Some(Origin::Minimized(
                key.and_then(|k| self.workspaces.index_for_key(k)),
            ))
        } else {
            None
        }
    }

    fn can_bring_here(&self, window: &Window) -> bool {
        if !window.alive()
            || self.lock.locked
            || self.setup_active()
            || self.carried.is_some()
            || self.taken_button.is_some()
            || self.seat.get_keyboard().is_some_and(|k| k.is_grabbed())
            || self.seat.get_pointer().is_some_and(|p| p.is_grabbed())
            || memory(window, |m| m.installer || m.resize.is_some())
            || self.space.outputs().any(|output| {
                layer_map_for_output(output).layers().any(|layer| {
                    layer.cached_state().keyboard_interactivity == KeyboardInteractivity::Exclusive
                })
            })
        {
            return false;
        }
        // Check both directions, including dialogs still waiting for their first buffer.
        let Some(top) = window.toplevel() else {
            return false;
        };
        let parents = self
            .open_windows()
            .chain(&self.pending)
            .filter_map(|w| w.toplevel()?.parent());
        independent(top.wl_surface(), top.parent(), parents)
    }

    pub(super) fn switcher_caption(
        &self,
        window: &Window,
        position: Option<(usize, usize)>,
        width: f64,
    ) -> String {
        let Some(origin) = self.switcher_origin(window) else {
            return String::new();
        };
        let can_bring = matches!(origin, Origin::Parked(_)) && self.can_bring_here(window);
        origin.caption(position, width, can_bring)
    }

    pub(super) fn switcher_bring(&mut self) {
        // Consume even a refused pick: releasing Alt or Super must not take
        // the ordinary focus path and switch desktops behind the user's back.
        let Some(open) = self.switcher.open.take() else {
            return;
        };
        if let Some(window) = open.windows.get(open.selected)
            && self.space.output_geometry(&open.output).is_some()
            && self.can_bring_here(window)
            && let Some(origin) = self.switcher_origin(window)
        {
            self.interrupt_swipe();
            self.focus_here(window, origin);
        }
        self.refresh_pointer();
        self.queue_redraw();
    }

    fn focus_here(&mut self, window: &Window, origin: Origin) {
        if let Origin::Parked(from) = origin {
            let Some((_, at)) = self.workspaces.take_parked(from, |(w, _)| w == window) else {
                return;
            };
            // Hotplug already rehomes parked coordinates. Refit just this
            // window; the normal mosaic pass runs before the next frame.
            self.space.map_element(window.clone(), at, false);
            let appeared = self.animations.begin(motion::ENTER);
            let (snap, fullscreen) = memory(window, |m| {
                m.morph = None;
                m.appeared = appeared;
                (m.snap, m.fullscreen)
            });
            if fullscreen {
                self.set_fullscreen(window, true);
            } else if let Some(snap) = snap {
                self.snap(window, snap);
            }
            self.refresh_window_scale(window);
            self.tidy_workspaces();
        }
        // Focus already restores minimised windows onto the current workspace.
        self.focus(Some(window));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neither_side_of_a_dialog_can_be_brought_alone() {
        let open = [5, 6];
        let pending = [9];
        let parents = || open.into_iter().chain(pending);
        assert!(independent(&1, None, parents()));
        assert!(!independent(&1, Some(5), parents()));
        assert!(!independent(&5, None, parents()));
        assert!(!independent(&9, None, parents()));
    }

    #[test]
    fn only_a_transferable_remote_window_advertises_the_shortcut() {
        let remote = Origin::Parked(2);
        let full = remote.caption(None, 320.0, true);
        assert!(full.contains("Escritorio 3"));
        assert!(full.contains("Mayús+Intro para traer aquí"));
        assert_eq!(remote.caption(None, 320.0, false), "Escritorio 3");
        assert_eq!(Origin::Here(0).caption(None, 320.0, true), "Escritorio 1");
        assert_eq!(
            Origin::Minimized(None).caption(None, 320.0, true),
            "Minimizada"
        );
        assert_eq!(
            Origin::Minimized(Some(1)).caption(None, 320.0, true),
            "Escritorio 2  ·  Minimizada"
        );
    }

    #[test]
    fn a_narrow_screen_prioritizes_position_and_workspace() {
        let position = Some((23, 100));
        let remote = Origin::Parked(1);
        assert_eq!(remote.caption(position, 78.0, true), "23/100");
        assert_eq!(remote.caption(position, 140.0, true), "23/100  ·  E2");
        assert_eq!(
            remote.caption(position, 250.0, true),
            "23/100  ·  E2  ·  Mayús+Intro"
        );
        assert!(
            remote
                .caption(position, 410.0, true)
                .contains("Mayús+Intro para traer aquí")
        );
    }
}
