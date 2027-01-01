// SPDX-License-Identifier: GPL-3.0-or-later
//! The locked screen, over ext-session-lock. While it lasts only the lock's own surfaces are
//! drawn and only they are typed into. A lock whose program dies stays locked.

use std::time::{Duration, Instant};

use smithay::{
    backend::input::InputTime,
    backend::renderer::{
        element::{Kind, surface::render_elements_from_surface_tree},
        gles::GlesRenderer,
    },
    input::pointer::CursorImageStatus,
    output::Output,
    reexports::{
        wayland_protocols::ext::session_lock::v1::server::ext_session_lock_v1::ExtSessionLockV1,
        wayland_server::{
            Resource, protocol::wl_output::WlOutput, protocol::wl_surface::WlSurface,
        },
    },
    utils::{Logical, Point, SERIAL_COUNTER},
    wayland::session_lock::{
        LockSurface, SessionLockHandler, SessionLockManagerState, SessionLocker,
    },
};

use crate::{State, binds::Action, render::Frame};

/// How long after the lock's program dies before another is started, and how many times.
const AGAIN: Duration = Duration::from_secs(2);
const TRIES: u8 = 3;

/// Whether a program may take the lock: the screen is free, or whoever held it is gone.
fn may_take(locked: bool, holder_alive: bool) -> bool {
    !locked || !holder_alive
}

/// The shortcuts that still work over the lock.
pub fn works_locked(action: Action) -> bool {
    matches!(action, Action::Console(_) | Action::Media(_) | Action::Lock)
}

pub struct Lock {
    pub manager: SessionLockManagerState,
    pub locked: bool,
    holder: Option<ExtSessionLockV1>,
    surfaces: Vec<(Output, LockSurface)>,
    /// The program to tell once a picture without the windows has been drawn.
    confirm: Option<SessionLocker>,
    /// When the lock's program was last started again, and how often.
    restarted: Option<Instant>,
    restarts: u8,
}

impl Lock {
    pub fn new(manager: SessionLockManagerState) -> Self {
        Self {
            manager,
            locked: false,
            holder: None,
            surfaces: Vec::new(),
            confirm: None,
            restarted: None,
            restarts: 0,
        }
    }

    fn alive(&self) -> bool {
        self.holder.as_ref().is_some_and(Resource::is_alive)
    }

    fn surface_on(&self, output: &Output) -> Option<&LockSurface> {
        let found = self.surfaces.iter().find(|(shown, _)| shown == output);
        found.map(|(_, surface)| surface).filter(|s| s.alive())
    }
}

impl State {
    /// Starts the program that locks the screen, unless one holds it.
    pub fn start_lock(&mut self) {
        if self.lock.locked && self.lock.alive() {
            return;
        }
        let program = std::env::current_exe()
            .ok()
            .map(|engine| engine.with_file_name("nodalix-lock"));
        match program.as_deref().and_then(|program| program.to_str()) {
            Some(program) => self.spawn(program),
            None => tracing::warn!("nothing to lock the screen with"),
        }
    }

    /// Called on every turn of the engine: keeps the lock over everything.
    pub fn refresh_lock(&mut self) {
        if !self.lock.locked {
            return;
        }
        self.lock.surfaces.retain(|(_, surface)| surface.alive());
        for (output, surface) in &self.lock.surfaces {
            let Some(area) = self.space.output_geometry(output) else {
                continue;
            };
            let size = (area.size.w.unsigned_abs(), area.size.h.unsigned_abs()).into();
            let changed = surface.with_pending_state(|state| {
                let changed = state.size != Some(size);
                state.size = Some(size);
                changed
            });
            if changed {
                surface.send_configure();
            }
        }
        self.focus_lock();
        let due = self.lock.restarted.is_none_or(|at| at.elapsed() >= AGAIN);
        if !self.lock.alive() && self.lock.restarts < TRIES && due {
            self.lock.restarts += 1;
            self.lock.restarted = Some(Instant::now());
            tracing::warn!("the lock's program is gone; starting it again");
            self.start_lock();
        }
    }

    /// Gives the keyboard to the lock, or to nobody.
    pub fn focus_lock(&mut self) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        let surface = self
            .lock
            .surfaces
            .iter()
            .find(|(_, surface)| surface.alive())
            .map(|(_, surface)| surface.wl_surface().clone());
        if keyboard.current_focus() != surface {
            keyboard.set_focus(self, surface, SERIAL_COUNTER.next_serial());
        }
    }

    /// The lock's surface under a point, where its top left corner is.
    pub fn lock_under(&self, at: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        let output = self.space.output_under(at).next()?;
        let origin = self.space.output_geometry(output)?.loc;
        let surface = self.lock.surface_on(output)?;
        Some((surface.wl_surface().clone(), origin.to_f64()))
    }

    /// What a locked screen shows.
    pub fn lock_elements(&self, renderer: &mut GlesRenderer, output: &Output) -> Vec<Frame> {
        let Some(surface) = self.lock.surface_on(output) else {
            return Vec::new();
        };
        let scale = output.current_scale().fractional_scale();
        render_elements_from_surface_tree(
            renderer,
            surface.wl_surface(),
            (0, 0),
            scale,
            1.0,
            Kind::Unspecified,
        )
    }

    pub fn lock_surfaces_of(&self, output: &Output) -> Option<WlSurface> {
        self.lock.surface_on(output).map(|s| s.wl_surface().clone())
    }

    /// A picture has been drawn: the lock's program can be told nothing else shows.
    pub fn lock_drawn(&mut self) {
        if let Some(confirm) = self.lock.confirm.take() {
            confirm.lock();
        }
    }
}

impl SessionLockHandler for State {
    fn lock_state(&mut self) -> &mut SessionLockManagerState {
        &mut self.lock.manager
    }

    fn lock(&mut self, confirmation: SessionLocker) {
        if !may_take(self.lock.locked, self.lock.alive()) {
            // Dropped, which tells the program it was refused.
            return;
        }
        if !self.lock.locked {
            self.lock.restarts = 0;
        }
        self.cancel_screen_trial();
        self.lock.holder = Some(confirmation.ext_session_lock().clone());
        self.lock.surfaces.clear();
        self.lock.locked = true;
        self.ghosts.clear();
        self.interrupt_swipe();
        self.hide_workspace_indicator();
        self.lock.confirm = Some(confirmation);

        self.close_launcher();
        self.close_cards();
        self.close_overview();
        self.close_switcher();
        self.tap = None;
        self.taken_button = None;
        self.cursor = CursorImageStatus::default_named();
        if let Some(keyboard) = self.seat.get_keyboard() {
            keyboard.unset_grab(self);
        }
        if let Some(pointer) = self.seat.get_pointer() {
            let serial = SERIAL_COUNTER.next_serial();
            pointer.unset_grab(self, serial, InputTime::now());
        }
        self.focus_lock();
        self.refresh_pointer();
        self.queue_redraw();
    }

    fn unlock(&mut self) {
        self.lock.locked = false;
        self.lock.holder = None;
        self.lock.surfaces.clear();
        self.lock.confirm = None;
        let top = self.space.elements().last().cloned();
        self.focus(top.as_ref());
        self.refresh_pointer();
        self.queue_redraw();
    }

    fn new_surface(&mut self, surface: LockSurface, output: WlOutput) {
        let Some(output) = Output::from_resource(&output) else {
            return;
        };
        if let Some(area) = self.space.output_geometry(&output) {
            surface.with_pending_state(|state| {
                state.size = Some((area.size.w.unsigned_abs(), area.size.h.unsigned_abs()).into());
            });
        }
        self.lock.surfaces.retain(|(shown, _)| *shown != output);
        self.lock.surfaces.push((output, surface));
        self.focus_lock();
    }

    // A program that gives up before it was told: if the screen was free, it stays free.
    fn lock_destroyed(&mut self, lock: &ExtSessionLockV1) {
        let ours = self.lock.holder.as_ref() == Some(lock);
        if ours && self.lock.confirm.take().is_some() && self.lock.restarts == 0 {
            self.unlock();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lock_is_only_taken_from_a_program_that_is_gone() {
        assert!(may_take(false, false));
        assert!(may_take(true, false));
        assert!(!may_take(true, true));
    }

    #[test]
    fn only_a_few_shortcuts_work_over_the_lock() {
        assert!(works_locked(Action::Console(2)));
        assert!(works_locked(Action::Media("volume-up")));
        assert!(works_locked(Action::Lock));
        for action in [
            Action::Close,
            Action::Terminal,
            Action::Apps,
            Action::Quit,
            Action::Minimize,
            Action::Fullscreen,
            Action::Restore,
            Action::Overview,
            Action::NextWorkspace,
            Action::MoveToNextWorkspace,
            Action::SwitchWindows {
                forward: true,
                held: crate::binds::Modifier::Super,
            },
        ] {
            assert!(!works_locked(action), "{action:?}");
        }
    }
}
