// SPDX-License-Identifier: GPL-3.0-or-later
//! Three fingers or more on the touchpad are the engine's: the overview, the application view
//! and the workspaces. Fewer, and every pinch, go to the program under the pointer.

use smithay::{
    backend::input::{
        Event, GestureBeginEvent, GestureEndEvent, GesturePinchUpdateEvent as _,
        GestureSwipeUpdateEvent as _, InputBackend, InputEvent,
    },
    input::pointer::{
        GestureHoldBeginEvent, GestureHoldEndEvent, GesturePinchBeginEvent, GesturePinchEndEvent,
        GesturePinchUpdateEvent, GestureSwipeBeginEvent, GestureSwipeEndEvent,
        GestureSwipeUpdateEvent,
    },
    utils::SERIAL_COUNTER,
};

use crate::{State, binds::Action};

/// How far the fingers travel before it counts.
const FAR: f64 = 60.0;

/// A swipe under way, if it is the engine's, and how far it has gone.
#[derive(Default)]
pub struct Swipe(Option<(f64, f64)>);

impl Swipe {
    /// Fingers were put down: says whether the swipe is the engine's.
    pub fn begin(&mut self, fingers: u32) -> bool {
        self.0 = (fingers >= 3).then_some((0.0, 0.0));
        self.taken()
    }

    pub fn taken(&self) -> bool {
        self.0.is_some()
    }

    /// The fingers moved; says whether that was the engine's to hear.
    pub fn update(&mut self, x: f64, y: f64) -> bool {
        if let Some(moved) = &mut self.0 {
            moved.0 += x;
            moved.1 += y;
        }
        self.taken()
    }

    /// The fingers were lifted: what that asks for, with the overview and the application
    /// view as they are.
    pub fn end(&mut self, cancelled: bool, overview: bool, apps: bool) -> Option<Action> {
        let (x, y) = self.0.take()?;
        if cancelled || x.abs().max(y.abs()) < FAR {
            return None;
        }
        if x.abs() > y.abs() {
            return Some(if x < 0.0 {
                Action::NextWorkspace
            } else {
                Action::PreviousWorkspace
            });
        }
        if y < 0.0 {
            // Up: the windows, and from there the applications.
            match (overview, apps) {
                (_, true) => None,
                (true, false) => Some(Action::Apps),
                (false, false) => Some(Action::Overview),
            }
        } else if overview {
            Some(Action::Overview)
        } else {
            apps.then_some(Action::Apps)
        }
    }
}

impl State {
    /// A gesture on the touchpad: the engine's own, or passed to the program under the pointer.
    pub fn gesture<B: InputBackend>(&mut self, event: InputEvent<B>) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let serial = SERIAL_COUNTER.next_serial();
        match event {
            InputEvent::GestureSwipeBegin { event } => {
                if !self.swipe.begin(event.fingers()) {
                    let time = event.time();
                    let fingers = event.fingers();
                    pointer.gesture_swipe_begin(
                        self,
                        &GestureSwipeBeginEvent {
                            serial,
                            time,
                            fingers,
                        },
                    );
                }
            }
            InputEvent::GestureSwipeUpdate { event } => {
                if !self.swipe.update(event.delta_x(), event.delta_y()) {
                    let time = event.time();
                    let delta = event.delta();
                    pointer.gesture_swipe_update(self, &GestureSwipeUpdateEvent { time, delta });
                }
            }
            InputEvent::GestureSwipeEnd { event } => {
                if self.swipe.taken() {
                    let overview = self.overview_open();
                    let apps = self.launcher_open();
                    if let Some(action) = self.swipe.end(event.cancelled(), overview, apps) {
                        self.run(action);
                    }
                } else {
                    let time = event.time();
                    let cancelled = event.cancelled();
                    pointer.gesture_swipe_end(
                        self,
                        &GestureSwipeEndEvent {
                            serial,
                            time,
                            cancelled,
                        },
                    );
                }
            }
            InputEvent::GesturePinchBegin { event } => {
                let time = event.time();
                let fingers = event.fingers();
                pointer.gesture_pinch_begin(
                    self,
                    &GesturePinchBeginEvent {
                        serial,
                        time,
                        fingers,
                    },
                );
            }
            InputEvent::GesturePinchUpdate { event } => {
                let update = GesturePinchUpdateEvent {
                    time: event.time(),
                    delta: event.delta(),
                    scale: event.scale(),
                    rotation: event.rotation(),
                };
                pointer.gesture_pinch_update(self, &update);
            }
            InputEvent::GesturePinchEnd { event } => {
                let time = event.time();
                let cancelled = event.cancelled();
                pointer.gesture_pinch_end(
                    self,
                    &GesturePinchEndEvent {
                        serial,
                        time,
                        cancelled,
                    },
                );
            }
            InputEvent::GestureHoldBegin { event } => {
                let time = event.time();
                let fingers = event.fingers();
                pointer.gesture_hold_begin(
                    self,
                    &GestureHoldBeginEvent {
                        serial,
                        time,
                        fingers,
                    },
                );
            }
            InputEvent::GestureHoldEnd { event } => {
                let time = event.time();
                let cancelled = event.cancelled();
                pointer.gesture_hold_end(
                    self,
                    &GestureHoldEndEvent {
                        serial,
                        time,
                        cancelled,
                    },
                );
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn swipe(fingers: u32, x: f64, y: f64, overview: bool, apps: bool) -> Option<Action> {
        let mut swipe = Swipe::default();
        swipe.begin(fingers);
        // It comes in small steps.
        for _ in 0..10 {
            swipe.update(x / 10.0, y / 10.0);
        }
        swipe.end(false, overview, apps)
    }

    #[test]
    fn up_shows_the_windows_and_then_the_applications() {
        for fingers in [3, 4] {
            assert_eq!(
                swipe(fingers, 5.0, -200.0, false, false),
                Some(Action::Overview)
            );
            assert_eq!(swipe(fingers, 5.0, -200.0, true, false), Some(Action::Apps));
        }
        assert_eq!(swipe(3, 0.0, -200.0, false, true), None);
    }

    #[test]
    fn down_goes_back() {
        assert_eq!(swipe(3, 0.0, 200.0, true, false), Some(Action::Overview));
        assert_eq!(swipe(3, 0.0, 200.0, false, true), Some(Action::Apps));
        assert_eq!(swipe(3, 0.0, 200.0, false, false), None);
    }

    #[test]
    fn sideways_the_workspace_follows_the_fingers() {
        assert_eq!(
            swipe(3, -200.0, 30.0, false, false),
            Some(Action::NextWorkspace)
        );
        assert_eq!(
            swipe(4, 200.0, -30.0, true, false),
            Some(Action::PreviousWorkspace)
        );
    }

    #[test]
    fn a_short_one_or_one_taken_back_does_nothing() {
        assert_eq!(swipe(3, 20.0, -30.0, false, false), None);
        let mut swipe = Swipe::default();
        assert!(swipe.begin(3));
        assert!(swipe.update(0.0, -300.0));
        assert_eq!(swipe.end(true, false, false), None);
    }

    #[test]
    fn two_fingers_are_the_programs() {
        let mut swipe = Swipe::default();
        assert!(!swipe.begin(2));
        assert!(!swipe.update(0.0, -300.0));
        assert!(!swipe.taken());
        assert_eq!(swipe.end(false, false, false), None);
    }
}
