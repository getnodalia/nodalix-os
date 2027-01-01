// SPDX-License-Identifier: GPL-3.0-or-later
//! Keys and pointer: shortcuts first, then whatever is under them.

mod overview;
mod swipe;
pub(crate) use swipe::Swipe;

use smithay::{
    backend::input::{
        AbsolutePositionEvent, Axis, AxisSource, ButtonState, Device, Event, GestureBeginEvent,
        GestureEndEvent, GestureSwipeUpdateEvent, InputBackend, InputEvent, InputTime, KeyState,
        KeyboardKeyEvent, PointerAxisEvent, PointerButtonEvent, PointerMotionEvent,
    },
    desktop::{WindowSurfaceType, layer_map_for_output},
    input::{
        keyboard::{FilterResult, KeyboardTarget, Keysym, ModifiersState},
        pointer::{AxisFrame, ButtonEvent, GrabStartData, MotionEvent, RelativeMotionEvent},
    },
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    utils::{Logical, Point, SERIAL_COUNTER},
    wayland::{
        compositor::RegionAttributes,
        pointer_constraints::{PointerConstraint, with_pointer_constraint},
        shell::wlr_layer::{KeyboardInteractivity, Layer},
    },
};

use crate::{
    State,
    binds::{self, Action, Modifier},
    dock,
    geometry::{self, Snap},
    grabs::Edges,
    lock,
    overview::Press,
    state::Backend,
    switcher,
    windows::memory,
};

mod workspace_scroll;
pub(crate) use workspace_scroll::WorkspaceScroll;

const BUTTON_LEFT: u32 = 0x110;
const BUTTON_RIGHT: u32 = 0x111;

/// Terminals to try for the shortcut, Nodalix's first.
const TERMINALS: [&str; 7] = [
    "nodalix-terminal",
    "foot",
    "ptyxis",
    "kgx",
    "alacritty",
    "kitty",
    "weston-terminal",
];

fn clipboard_key(mods: &ModifiersState, sym: Keysym) -> bool {
    mods.logo
        && !mods.ctrl
        && !mods.alt
        && !mods.shift
        && !mods.iso_level3_shift
        && !mods.iso_level5_shift
        && matches!(sym, Keysym::c | Keysym::v)
}

fn clipboard_modifiers(mut mods: ModifiersState, app_id: &str) -> ModifiersState {
    // Core XKB modifier slots: Shift = 0, Control = 2. Only advertise
    // this chord to the focused client. Keep physical XKB state, locks
    // and the selected keyboard layout untouched.
    let id = app_id.to_ascii_lowercase();
    mods.logo = false;
    mods.ctrl = true;
    mods.shift = id.contains("terminal")
        || id.ends_with("console")
        || id.ends_with("konsole")
        || TERMINALS
            .iter()
            .chain(["wezterm", "ghostty", "tilix", "xterm"].iter())
            .any(|name| id.ends_with(name));
    mods.serialized.depressed = (1 << 2) | u32::from(mods.shift);
    mods.serialized.latched = 0;
    mods
}

fn installed(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(program).is_file()))
}

/// What a program asked of the pointer.
enum Held {
    Free,
    Still,
    Within(Option<RegionAttributes>),
}

impl State {
    pub fn handle_input<B: InputBackend>(&mut self, event: InputEvent<B>) {
        // Plugging things in is not somebody being there.
        if !matches!(
            event,
            InputEvent::DeviceAdded { .. } | InputEvent::DeviceRemoved { .. }
        ) {
            self.idle_notifier.notify_activity(&self.seat);
            self.wake_screens();
        }
        // A competing input takes effect against the real workspace, even if
        // the touchpad never sends its final event (unplug or seat suspend).
        if matches!(
            event,
            InputEvent::Keyboard { .. }
                | InputEvent::PointerButton { .. }
                | InputEvent::PointerAxis { .. }
                | InputEvent::DeviceRemoved { .. }
                | InputEvent::TouchDown { .. }
                | InputEvent::GesturePinchBegin { .. }
                | InputEvent::GestureHoldBegin { .. }
        ) {
            self.interrupt_swipe();
        }
        match event {
            InputEvent::DeviceRemoved { .. } => {
                self.dismiss_edge();
            }
            InputEvent::Keyboard { event } => self.key::<B>(&event),
            InputEvent::GestureSwipeBegin { event } => {
                self.swipe_begin(event.device().id(), event.time().micros(), event.fingers());
            }
            InputEvent::GestureSwipeUpdate { event } => self.swipe_update(
                &event.device().id(),
                event.time().micros(),
                [event.delta_x(), event.delta_y()],
            ),
            InputEvent::GestureSwipeEnd { event } => {
                self.swipe_end(
                    &event.device().id(),
                    event.time().micros(),
                    event.cancelled(),
                );
            }
            InputEvent::PointerMotionAbsolute { event } => {
                let Some(screen) = self
                    .space
                    .outputs()
                    .next()
                    .and_then(|o| self.space.output_geometry(o))
                else {
                    return;
                };
                let at = event.position_transformed(screen.size) + screen.loc.to_f64();
                self.move_pointer(at, event.time());
                self.hover();
            }
            // A mouse on the real screens says how far it moved, not where it is.
            InputEvent::PointerMotion { event } => {
                self.travel::<B>(&event);
                self.hover();
            }
            InputEvent::PointerButton { event } => {
                self.button(event.button_code(), event.state(), event.time());
            }
            InputEvent::PointerAxis { event } => self.scroll::<B>(&event),
            _ => {}
        }
    }

    fn key<B: InputBackend>(&mut self, event: &B::KeyboardKeyEvent) {
        let Some(keyboard) = self.seat.get_keyboard() else {
            return;
        };
        if self.lock.locked {
            self.focus_lock();
        }
        let code = event.key_code();
        let pressed = event.state() == KeyState::Pressed;
        let serial = SERIAL_COUNTER.next_serial();
        let mut tapped = false;
        let mut clipboard = false;
        let direct = !keyboard.is_grabbed()
            && self.modifier == Modifier::Super
            && !self.lock.locked
            && !self.overview_open()
            && !self.switcher_open()
            && !self.setup_active();
        let action = keyboard.input(
            self,
            code,
            event.state(),
            serial,
            event.time(),
            |state, mods, key| {
                let sym = key.modified_sym();
                // Super alone, pressed and let go, opens the overview.
                if pressed {
                    state.tap = (!state.lock.locked
                        && state.modifier == Modifier::Super
                        && matches!(sym, Keysym::Super_L | Keysym::Super_R))
                    .then_some(code);
                } else if state.tap == Some(code) {
                    // The program saw it go down, so it sees it come up.
                    state.tap = None;
                    tapped = true;
                }
                if !pressed {
                    if state.is_repeating(code) {
                        state.media_released();
                    }
                    return if state.swallowed.remove(&code) {
                        FilterResult::Intercept(None)
                    } else {
                        FilterResult::Forward
                    };
                }
                if direct
                    && key
                        .raw_latin_sym_or_raw_current_sym()
                        .is_some_and(|sym| clipboard_key(mods, sym))
                {
                    clipboard = true;
                    state.swallowed.insert(code);
                    return FilterResult::Intercept(None);
                }
                if sym == Keysym::Escape
                    && !state.lock.locked
                    && !state.switcher_open()
                    && !state.overview_open()
                    && (state.dismiss_edge() || state.dismiss_snap())
                {
                    state.swallowed.insert(code);
                    return FilterResult::Intercept(None);
                }
                // Ctrl+Alt+F1 and friends arrive as their own keys.
                if let Some(word) = binds::media(sym) {
                    state.swallowed.insert(code);
                    return FilterResult::Intercept(Some(Action::Media(word)));
                }
                let raw = key.raw_latin_sym_or_raw_current_sym();
                let action = binds::console(sym).or_else(|| {
                    let sym = raw?;
                    if state.mosaic.on
                        && !state.overview_open()
                        && let Some(action) = binds::neighbour(state.modifier, mods, sym)
                    {
                        return Some(action);
                    }
                    binds::action(state.modifier, mods, sym)
                });
                let action = action.filter(|&action| match action {
                    Action::SendToScreen(_) => state.space.outputs().nth(1).is_some(),
                    Action::GoToWorkspace(to) | Action::SendToWorkspace(to) => {
                        to < state.workspaces.count()
                    }
                    _ => true,
                });
                // While the switcher is up, the keys are its own.
                let action = if state.switcher_open()
                    && !sym.is_modifier_key()
                    && !matches!(action, Some(Action::Lock | Action::Console(_)))
                {
                    raw.and_then(|sym| switcher::Press::of(sym, mods.shift))
                        .map(Action::InSwitcher)
                } else {
                    action
                };
                // Over the lock the other shortcuts are only keys of the password.
                let action =
                    action.filter(|&action| !state.lock.locked || lock::works_locked(action));
                // In the overview nothing is typed into the programs.
                let taken = action.is_some()
                    || ((state.overview_open() || state.switcher_open()) && !sym.is_modifier_key());
                if !taken {
                    return FilterResult::Forward;
                }
                let first = state.swallowed.insert(code);
                if state.overview_open() && !state.lock.locked && !state.switcher_open() {
                    FilterResult::Intercept(overview::action(
                        action,
                        raw.unwrap_or(sym),
                        sym,
                        mods,
                        first,
                    ))
                } else {
                    FilterResult::Intercept(action)
                }
            },
        );
        if clipboard {
            if let Some(focus) = keyboard.current_focus() {
                let app = self
                    .focused_window()
                    .map(|w| crate::toplevels::app_id(&w))
                    .unwrap_or_default();
                let original = keyboard.modifier_state();
                let seat = self.seat.clone();
                focus.modifiers(&seat, self, clipboard_modifiers(original, &app), serial);
                for phase in [KeyState::Pressed, KeyState::Released] {
                    keyboard.input_forward(
                        self,
                        code,
                        phase,
                        SERIAL_COUNTER.next_serial(),
                        event.time(),
                        false,
                    );
                }
                focus.modifiers(&seat, self, original, SERIAL_COUNTER.next_serial());
            }
            return;
        }
        // Letting go of the key that brought the switcher up chooses.
        if let Some(mods) = self.seat.get_keyboard().map(|k| k.modifier_state()) {
            self.switcher_held(&mods);
        }
        if let Some(Some(Action::Media(word))) = action {
            self.media_pressed(code, word);
        } else if let Some(Some(action)) = action {
            self.run(action);
        } else if tapped {
            self.run(Action::Overview);
        }
    }

    pub fn run(&mut self, action: Action) {
        // Preserve the console, lock and media keys throughout setup.
        if (self.lock.locked || self.setup_active()) && !lock::works_locked(action) {
            return;
        }
        if self.overview_open() {
            match action {
                Action::Overview
                | Action::InOverview(_)
                | Action::Console(_)
                | Action::Media(_)
                | Action::Capture(_)
                | Action::Lock
                | Action::Quit => {}
                // The window marked, not the one that was being written to.
                Action::SendToScreen(dir) => return self.overview_press(Press::SendToScreen(dir)),
                // The overview already uses Shift+arrows to move between outputs.
                Action::Third { left } => {
                    use crate::overview::Direction;
                    let dir = if left {
                        Direction::Left
                    } else {
                        Direction::Right
                    };
                    return self.overview_press(Press::SendToScreen(dir));
                }
                Action::Close => return self.overview_press(Press::CloseWindow),
                Action::PreviousWorkspace => return self.overview_press(Press::PreviousWorkspace),
                Action::NextWorkspace => return self.overview_press(Press::NextWorkspace),
                Action::MoveToPreviousWorkspace => return self.overview_press(Press::SendPrevious),
                Action::MoveToNextWorkspace => return self.overview_press(Press::SendNext),
                Action::GoToWorkspace(to) => return self.overview_press(Press::Visit(to)),
                Action::SendToWorkspace(to) => return self.overview_press(Press::SendMarked(to)),
                Action::LastWorkspace => return self.overview_press(Press::Back),
                _ => self.close_overview(),
            }
        }
        let focused = self.focused_window();
        match (action, focused) {
            // Dealt with where the key is, which also says when it is let go.
            (Action::Media(_), _) => {}
            (Action::Terminal, _) => {
                let terminal = std::env::var("NODALIX_TERMINAL").ok().or_else(|| {
                    TERMINALS
                        .into_iter()
                        .find(|name| installed(name))
                        .map(String::from)
                });
                match terminal {
                    Some(terminal) => self.spawn(&terminal),
                    None => tracing::warn!("no terminal found; set NODALIX_TERMINAL"),
                }
            }
            (Action::Apps, _) => self.toggle_launcher(),
            (Action::Overview, _) => self.toggle_overview(),
            (Action::Mosaic, _) => self.toggle_mosaic(),
            (Action::Loose, Some(window)) => self.toggle_loose(&window),
            (Action::InOverview(press), _) => self.overview_press(press),
            (Action::Console(console), _) => {
                if let Some(Backend::Session(session)) = &mut self.backend {
                    session.change_console(console);
                }
            }
            (Action::Quit, _) => self.loop_signal.stop(),
            (Action::Lock, _) => {
                self.close_switcher();
                self.start_lock();
            }
            (Action::Capture(shot), window) => self.capture_screen(shot, window),
            (Action::SwitchWindows { forward, held }, _) => self.switch_windows(forward, held),
            (Action::InSwitcher(press), _) => self.switcher_press(press),
            (Action::PreviousWorkspace, _) => {
                self.switch_workspace(self.workspaces.active().saturating_sub(1));
            }
            (Action::NextWorkspace, _) => self.switch_workspace(self.workspaces.active() + 1),
            (Action::GoToWorkspace(to), _) => self.switch_workspace(to),
            (Action::LastWorkspace, _) => {
                if let Some(to) = self.workspaces.previous() {
                    self.switch_workspace(to);
                }
            }
            (Action::SendToWorkspace(to), Some(window)) => self.send_to_workspace(&window, to),
            (Action::MoveToPreviousWorkspace, Some(window)) => {
                let to = self.workspaces.active().saturating_sub(1);
                self.move_to_workspace(&window, to);
            }
            (Action::MoveToNextWorkspace, Some(window)) => {
                self.move_to_workspace(&window, self.workspaces.active() + 1);
            }
            (Action::SendToScreen(dir), Some(window)) => self.send_window_to_screen(&window, dir),
            (Action::Neighbour { direction, swap }, Some(window)) => {
                self.mosaic_neighbour(&window, direction, swap);
            }
            (Action::Minimize, Some(window)) => self.minimize(&window),
            (Action::Close, Some(window)) => self.close(&window),
            (Action::Maximize, Some(window)) => self.snap(&window, Snap::Maximized),
            (Action::SnapLeft, Some(window)) => self.snap(&window, Snap::Left),
            (Action::SnapRight, Some(window)) => self.snap(&window, Snap::Right),
            (Action::Third { left }, Some(window)) => {
                let Some(output) = self.output_of(&window) else {
                    return;
                };
                let current = memory(&window, |m| if m.fullscreen { None } else { m.snap });
                if let Some(snap) =
                    binds::third(current, left, |snap| self.snap_fits(&window, snap, &output))
                {
                    self.snap(&window, snap);
                }
            }
            (Action::Corner { upper }, Some(window)) => {
                if let Some(output) = self.output_of(&window) {
                    let center = self.place_of(&window).x + window.geometry().size.w / 2;
                    let side = Snap::corner(
                        memory(&window, |m| m.snap),
                        self.usable_area(&output),
                        center,
                        upper,
                    );
                    self.snap_on(&window, side, &output);
                }
            }
            (Action::Restore, Some(window)) => self.restore(&window),
            (Action::Fullscreen, Some(window)) => {
                let on = memory(&window, |m| m.fullscreen);
                self.set_fullscreen(&window, !on);
            }
            (_, None) => {}
        }
    }

    /// The surface at a point and where its top left corner is, from the front to the back.
    pub fn surface_under(
        &self,
        at: Point<f64, Logical>,
    ) -> Option<(WlSurface, Point<f64, Logical>)> {
        if self.lock.locked {
            return self.lock_under(at);
        }
        if self.switcher_open() {
            return None;
        }
        let output = self.space.output_under(at).next()?;
        let origin = self.space.output_geometry(output)?.loc;
        let local = at - origin.to_f64();
        // Asked first: it looks at the layers itself, and they cannot be held twice.
        let covered = self.fullscreen_on(output).is_some();
        let dock_away = self.dock_hidden(output);
        let layers = layer_map_for_output(output);
        let on_layer = |layer: Layer| {
            let found = layers
                .layer_under(layer, local)
                .filter(|found| !(dock_away && found.namespace() == dock::NAMESPACE))?;
            let place = layers.layer_geometry(found)?.loc;
            found
                .surface_under(local - place.to_f64(), WindowSurfaceType::ALL)
                .map(|(surface, offset)| (surface, (offset + place + origin).to_f64()))
        };
        let on_window = || {
            let (window, place) = self.space.element_under(at)?;
            window
                .surface_under(at - place.to_f64(), WindowSurfaceType::ALL)
                .map(|(surface, offset)| (surface, (offset + place).to_f64()))
        };
        // A full screen window covers the bar.
        if self.overview_open() {
            // The windows shown there are pictures: only the bar and the like take the pointer.
            return on_layer(Layer::Overlay).or_else(|| on_layer(Layer::Top));
        }
        if covered {
            return on_layer(Layer::Overlay).or_else(on_window);
        }
        on_layer(Layer::Overlay)
            .or_else(|| on_layer(Layer::Top))
            .or_else(on_window)
            .or_else(|| on_layer(Layer::Bottom))
            .or_else(|| on_layer(Layer::Background))
    }

    /// Moves the pointer as far as the mouse did, unless a program holds it.
    fn travel<B: InputBackend>(&mut self, event: &B::PointerMotionEvent) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let at = pointer.current_location();
        let under = self.surface_under(at);
        let mut held = Held::Free;
        if let Some((surface, origin)) = &under {
            with_pointer_constraint(surface, &pointer, |constraint| {
                let Some(constraint) = constraint else {
                    return;
                };
                let here = (at - *origin).to_i32_round();
                if !constraint.is_active()
                    || !constraint.region().is_none_or(|area| area.contains(here))
                {
                    return;
                }
                held = match &*constraint {
                    PointerConstraint::Locked(_) => Held::Still,
                    PointerConstraint::Confined(confined) => {
                        Held::Within(confined.region().cloned())
                    }
                };
            });
        }
        // Games read the mouse's own movement, even with the pointer still.
        pointer.relative_motion(
            self,
            under.clone(),
            &RelativeMotionEvent {
                delta: event.delta(),
                delta_unaccel: event.delta_unaccel(),
                time: event.time(),
            },
        );
        let screens: Vec<_> = self
            .space
            .outputs()
            .filter_map(|o| self.space.output_geometry(o))
            .collect();
        let wanted = geometry::clamp(at + event.delta(), &screens);
        let to = match (held, under) {
            (Held::Free, _) => Some(wanted),
            (Held::Still, _) | (Held::Within(_), None) => None,
            // Kept inside: along an edge it still slides.
            (Held::Within(area), Some((surface, origin))) => {
                [wanted, (wanted.x, at.y).into(), (at.x, wanted.y).into()]
                    .into_iter()
                    .find(|&to| {
                        self.surface_under(to)
                            .is_some_and(|(under, _)| under == surface)
                            && area
                                .as_ref()
                                .is_none_or(|area| area.contains((to - origin).to_i32_round()))
                    })
            }
        };
        match to {
            Some(to) => self.move_pointer(to, event.time()),
            None => pointer.frame(self),
        }
    }

    /// Starts holding the pointer, if the program now under it asked for that.
    fn hold_pointer(&mut self) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let at = pointer.current_location();
        let Some((surface, origin)) = self.surface_under(at) else {
            return;
        };
        with_pointer_constraint(&surface, &pointer, |constraint| {
            if let Some(constraint) = constraint
                && !constraint.is_active()
                && constraint
                    .region()
                    .is_none_or(|area| area.contains((at - origin).to_i32_round()))
            {
                constraint.activate();
            }
        });
    }

    /// Marks what the mouse is over in the overview.
    fn hover(&mut self) {
        if self.switcher_open()
            && let Some(pointer) = self.seat.get_pointer()
        {
            self.switcher_hover(pointer.current_location());
        }
        if self.overview_open()
            && let Some(pointer) = self.seat.get_pointer()
        {
            self.overview_hover(pointer.current_location());
        }
    }

    /// Looks again at what is under the pointer, after what is shown there has changed.
    pub fn refresh_pointer(&mut self) {
        if let Some(pointer) = self.seat.get_pointer() {
            self.move_pointer(pointer.current_location(), InputTime::now());
        }
    }

    fn move_pointer(&mut self, at: Point<f64, Logical>, time: InputTime) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let under = self.surface_under(at);
        let serial = SERIAL_COUNTER.next_serial();
        pointer.motion(
            self,
            under,
            &MotionEvent {
                location: at,
                serial,
                time,
            },
        );
        pointer.frame(self);
        self.hold_pointer();
        // On the real screens the pointer is part of the picture.
        self.queue_redraw();
    }

    fn button(&mut self, button: u32, state: ButtonState, time: InputTime) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let serial = SERIAL_COUNTER.next_serial();
        if state == ButtonState::Pressed {
            self.tap = None;
            let at = pointer.current_location();
            if self.switcher_open() {
                self.taken_button = Some(button);
                self.switcher_click(at);
                return;
            }
            if self.overview_open() && self.surface_under(at).is_none() {
                if self.taken_button.is_some() {
                    return;
                }
                self.taken_button = Some(button);
                self.overview.scroll = WorkspaceScroll::default();
                self.overview_down(at, button == BUTTON_LEFT);
                return;
            }
        } else if self
            .taken_button
            .take_if(|taken| *taken == button)
            .is_some()
        {
            self.overview_up();
            return;
        }
        // Over the lock there is nothing to drag or bring forward.
        if state == ButtonState::Pressed && !pointer.is_grabbed() && !self.lock.locked {
            let at = pointer.current_location();
            let window = self
                .space
                .element_under(at)
                .map(|(window, place)| (window.clone(), place));
            let shortcut = self
                .seat
                .get_keyboard()
                .is_some_and(|k| self.modifier.held(&k.modifier_state()));
            if shortcut
                && !self.overview_open()
                && (button == BUTTON_LEFT || button == BUTTON_RIGHT)
                && let Some((window, place)) = window
            {
                self.focus(Some(&window));
                let start = GrabStartData {
                    focus: None,
                    button,
                    location: at,
                };
                // The grab starts before the press is delivered, so the program never sees it.
                if button == BUTTON_LEFT {
                    self.drag_move(window, start);
                } else {
                    let edges = Edges::nearest(at - place.to_f64(), window.geometry().size);
                    self.drag_resize(window, edges, start);
                }
                pointer.button(
                    self,
                    &ButtonEvent {
                        button,
                        state,
                        serial,
                        time,
                    },
                );
                pointer.frame(self);
                return;
            }
            self.focus_under(at);
        }
        pointer.button(
            self,
            &ButtonEvent {
                button,
                state,
                serial,
                time,
            },
        );
        // Smithay has now released the pointer mutex and unset the move grab.
        if self.finish_edge_drop() {
            self.refresh_pointer();
        } else {
            pointer.frame(self);
        }
        self.queue_redraw();
    }

    /// A click moves the keyboard to the window or bar under it.
    fn focus_under(&mut self, at: Point<f64, Logical>) {
        let Some((surface, _)) = self.surface_under(at) else {
            self.focus(None);
            return;
        };
        let layer = self.space.output_under(at).next().and_then(|output| {
            layer_map_for_output(output)
                .layer_for_surface(&surface, WindowSurfaceType::ALL)
                .map(|layer| {
                    (
                        layer.cached_state().keyboard_interactivity,
                        layer.wl_surface().clone(),
                    )
                })
        });
        match layer {
            // A bar that takes no typing leaves the keyboard where it was.
            Some((KeyboardInteractivity::None, _)) => {}
            Some((_, surface)) => {
                if let Some(keyboard) = self.seat.get_keyboard() {
                    keyboard.set_focus(self, Some(surface), SERIAL_COUNTER.next_serial());
                }
            }
            None => {
                let window = self
                    .space
                    .element_under(at)
                    .map(|(window, _)| window.clone());
                self.focus(window.as_ref());
            }
        }
    }

    fn scroll<B: InputBackend>(&mut self, event: &B::PointerAxisEvent) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        if self.switcher_open() {
            self.switcher_scroll(
                event.amount_v120(Axis::Vertical),
                event.amount(Axis::Vertical),
            );
            return;
        }
        if self.overview_open() {
            let axes = [Axis::Vertical, Axis::Horizontal];
            let press = self.overview.scroll.advance(
                event.time().micros(),
                axes.map(|axis| event.amount_v120(axis).unwrap_or_default()),
                axes.map(|axis| event.amount(axis).unwrap_or_default()),
                self.taken_button.is_some() || pointer.is_grabbed(),
            );
            if let Some(press) = press {
                self.overview_press(press);
            }
            return;
        }
        let mut frame = AxisFrame::new(event.time()).source(event.source());
        for axis in [Axis::Horizontal, Axis::Vertical] {
            let steps = event.amount_v120(axis);
            let amount = event
                .amount(axis)
                .unwrap_or_else(|| steps.unwrap_or(0.0) * 15.0 / 120.0);
            if amount != 0.0 {
                frame = frame.value(axis, amount);
                if let Some(steps) = steps {
                    frame = frame.v120(axis, steps as i32);
                }
            } else if event.source() == AxisSource::Finger {
                frame = frame.stop(axis);
            }
        }
        pointer.axis(self, frame);
        pointer.frame(self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_plain_super_copy_and_paste_are_translated() {
        let mut mods = ModifiersState {
            logo: true,
            ..Default::default()
        };
        assert!(clipboard_key(&mods, Keysym::c) && clipboard_key(&mods, Keysym::v));
        assert!(!clipboard_key(&mods, Keysym::x));
        assert_eq!(clipboard_modifiers(mods, "editor").serialized.depressed, 4);
        for id in [
            "os.nodalix.Terminal",
            "org.gnome.Console",
            "kitty",
            "com.mitchellh.ghostty",
        ] {
            assert_eq!(clipboard_modifiers(mods, id).serialized.depressed, 5);
        }
        mods.shift = true;
        assert!(!clipboard_key(&mods, Keysym::c));
        assert!(!clipboard_key(&ModifiersState::default(), Keysym::v));
    }
}
