// SPDX-License-Identifier: GPL-3.0-or-later
//! Keyboard state belongs to one focused surface. A timer or key-up from a
//! retired surface must never be redirected to a different display.
use super::{Event, Key, Modifiers, Screen};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Keys {
    pub focus: Option<Screen>,
    pub modifiers: Modifiers,
    // Preserve the key as it was mapped on key-down, even after Ctrl changes.
    // Text and keys handled by App::typed don't need a matching egui event.
    down: BTreeMap<u32, Option<Key>>,
}

impl Keys {
    pub fn enter(&mut self, screen: Screen) {
        *self = Self {
            focus: Some(screen),
            ..Self::default()
        };
    }

    pub fn leave(&mut self, screen: Screen) -> bool {
        if self.focus != Some(screen) {
            return false;
        }
        *self = Self::default();
        true
    }

    pub fn target(&self, code: u32, repeat: bool) -> Option<Screen> {
        self.focus
            .filter(|_| !repeat || self.down.contains_key(&code))
    }

    pub fn record(&mut self, code: u32, key: Option<Key>) {
        self.down.insert(code, key);
    }

    pub fn release(&mut self, code: u32) -> Option<(Screen, Event)> {
        let key = self.down.remove(&code)??;
        Some((
            self.focus?,
            Event::Key {
                key,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: self.modifiers,
            },
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unplug_does_not_redirect_a_repeat_or_release_to_the_other_display() {
        let mut keys = Keys::default();
        assert_eq!(keys.target(28, false), None);
        keys.enter(2);
        keys.record(28, Some(Key::Enter));
        keys.modifiers = Modifiers::CTRL;
        assert_eq!(keys.target(28, true), Some(2));
        assert!(keys.leave(2));
        assert_eq!(keys.target(28, false), None);
        keys.enter(1);
        assert!(!keys.leave(2));
        assert_eq!(keys.target(28, true), None);
        assert!(keys.release(28).is_none());
        assert_eq!(keys.modifiers, Modifiers::NONE);
        assert_eq!(keys.target(28, false), Some(1));
    }

    #[test]
    fn release_matches_the_original_shortcut_when_control_is_released_first() {
        let mut keys = Keys::default();
        keys.enter(7);
        keys.modifiers = Modifiers::CTRL;
        keys.record(2, Some(Key::Num1));
        keys.modifiers = Modifiers::NONE;
        assert!(matches!(
            keys.release(2),
            Some((
                7,
                Event::Key {
                    key: Key::Num1,
                    pressed: false,
                    repeat: false,
                    ..
                }
            ))
        ));
        assert!(keys.release(2).is_none());
        keys.record(33, None);
        assert_eq!(keys.target(33, true), Some(7));
        assert!(keys.release(33).is_none());
        assert_eq!(keys.target(33, true), None);
    }
}
