// SPDX-License-Identifier: GPL-3.0-or-later
//! Says when nobody is at the computer, over ext-idle-notify, and holds that back while a
//! window on screen asks for it, as a video or a game does.

use smithay::{
    reexports::wayland_server::{Resource, protocol::wl_surface::WlSurface},
    wayland::{
        compositor,
        idle_inhibit::IdleInhibitHandler,
        idle_notify::{IdleNotifierHandler, IdleNotifierState},
    },
};

use crate::State;

impl IdleNotifierHandler for State {
    fn idle_notifier_state(&mut self) -> &mut IdleNotifierState<Self> {
        &mut self.idle_notifier
    }
}

impl IdleInhibitHandler for State {
    fn inhibit(&mut self, surface: WlSurface) {
        self.inhibiting.push(surface);
    }

    fn uninhibit(&mut self, surface: WlSurface) {
        if let Some(index) = self.inhibiting.iter().position(|held| *held == surface) {
            self.inhibiting.swap_remove(index);
        }
    }
}

impl State {
    /// Called on every turn of the engine. Only a window that is on screen holds it back.
    pub fn refresh_idle(&mut self) {
        self.inhibiting.retain(Resource::is_alive);
        let held = !self.lock.locked
            && self.inhibiting.iter().any(|surface| {
                let mut root = surface.clone();
                while let Some(parent) = compositor::get_parent(&root) {
                    root = parent;
                }
                self.window_for(&root)
                    .is_some_and(|window| self.space.element_location(&window).is_some())
            });
        self.idle_notifier.set_is_inhibited(held);
    }
}
