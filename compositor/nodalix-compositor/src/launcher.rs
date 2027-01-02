// SPDX-License-Identifier: GPL-3.0-or-later
//! The application view is a program of its own that the engine starts, gives the keyboard to
//! and asks to leave.

use smithay::{
    desktop::{LayerSurface, layer_map_for_output},
    output::Output,
    utils::SERIAL_COUNTER,
    wayland::shell::wlr_layer::KeyboardInteractivity,
};

use crate::State;

/// The name the view gives its surface.
pub const NAMESPACE: &str = "launcher";
/// The card of quick settings, which is another such view.
pub const QUICK: &str = "quick";
pub const CLOCK: &str = "clock";
/// The cards that open over the windows from the bar. Only one view is open at a time.
pub const SEARCH: &str = "spotlight";
pub const CARDS: [&str; 5] = [QUICK, CLOCK, SEARCH, "appmenu", "spaces"];

/// Next to the engine's own program, unless `NODALIX_LAUNCHER` says otherwise.
fn program() -> Option<String> {
    std::env::var("NODALIX_LAUNCHER").ok().or_else(|| {
        let beside = std::env::current_exe()
            .ok()?
            .with_file_name("nodalix-launcher");
        beside.to_str().map(String::from)
    })
}

impl State {
    pub fn toggle_launcher(&mut self) {
        if self.close_view(SEARCH) {
            return;
        }
        match program() {
            Some(program) => self.spawn(&program),
            None => tracing::warn!("no application view found; set NODALIX_LAUNCHER"),
        }
    }

    /// Asks an open view to leave. Says whether there was one.
    pub fn close_launcher(&self) -> bool {
        self.close_view(NAMESPACE)
    }

    /// Closes whichever card is open.
    pub fn close_cards(&self) {
        for card in CARDS {
            self.close_view(card);
        }
    }

    /// Asks the open views of a name to leave. Says whether there was any.
    pub fn close_view(&self, namespace: &str) -> bool {
        let mut found = false;
        for output in self.space.outputs() {
            let map = layer_map_for_output(output);
            for layer in map.layers().filter(|layer| layer.namespace() == namespace) {
                layer.layer_surface().send_close();
                found = true;
            }
        }
        found
    }

    /// Gives the keyboard to a layer that asks to keep it, as the view does.
    pub fn focus_exclusive(&mut self, layer: &LayerSurface) {
        if self.lock.locked
            || layer.cached_state().keyboard_interactivity != KeyboardInteractivity::Exclusive
        {
            return;
        }
        let surface = layer.wl_surface().clone();
        if let Some(keyboard) = self.seat.get_keyboard()
            && keyboard.current_focus().as_ref() != Some(&surface)
        {
            keyboard.set_focus(self, Some(surface), SERIAL_COUNTER.next_serial());
        }
    }

    /// Whether the view is open and holds the keyboard's attention.
    pub fn launcher_open(&self) -> bool {
        self.space.outputs().any(|output| self.launcher_on(output))
    }

    /// Whether the view is open on this screen.
    pub fn launcher_on(&self, output: &Output) -> bool {
        layer_map_for_output(output)
            .layers()
            .any(|layer| layer.namespace() == NAMESPACE)
    }
}
