// SPDX-License-Identifier: GPL-3.0-or-later
//! The clipboard keys the terminal takes before the program in it sees them.

/// The keys that can mean copy or paste.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    C,
    V,
    Insert,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clip {
    Copy,
    Paste,
}

/// What a key pressed in the terminal does with the clipboard, if anything.
///
/// Ctrl+Insert and Shift+Insert are what Super+C and Super+V send. VTE on its own would paste the
/// selection, not the clipboard, on Shift+Insert. Ctrl+C copies only while something is selected,
/// so without a selection it is still the interrupt.
pub fn clipboard_key(key: Key, mods: Mods, has_selection: bool) -> Option<Clip> {
    if mods.alt || mods.ctrl == mods.shift {
        return None;
    }
    match (key, mods.ctrl) {
        (Key::Insert, false) | (Key::V, true) => Some(Clip::Paste),
        (Key::Insert | Key::C, true) if has_selection => Some(Clip::Copy),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CTRL: Mods = Mods {
        ctrl: true,
        shift: false,
        alt: false,
    };
    const SHIFT: Mods = Mods {
        ctrl: false,
        shift: true,
        alt: false,
    };

    // Super+C and Super+V send Ctrl+Insert and Shift+Insert: the clipboard, never the selection.
    #[test]
    fn insert_keys_are_the_clipboard() {
        assert_eq!(clipboard_key(Key::Insert, SHIFT, false), Some(Clip::Paste));
        assert_eq!(clipboard_key(Key::Insert, CTRL, true), Some(Clip::Copy));
    }

    #[test]
    fn ctrl_c_copies_only_a_selection_and_otherwise_stays_the_interrupt() {
        assert_eq!(clipboard_key(Key::C, CTRL, true), Some(Clip::Copy));
        assert_eq!(clipboard_key(Key::C, CTRL, false), None);
    }

    #[test]
    fn ctrl_v_pastes() {
        assert_eq!(clipboard_key(Key::V, CTRL, false), Some(Clip::Paste));
    }

    #[test]
    fn other_combinations_reach_the_program_or_the_window() {
        let plain = Mods::default();
        let both = Mods {
            shift: true,
            ..CTRL
        };
        let alt = Mods { alt: true, ..CTRL };
        for key in [Key::C, Key::V, Key::Insert] {
            assert_eq!(clipboard_key(key, plain, true), None);
            assert_eq!(clipboard_key(key, both, true), None);
            assert_eq!(clipboard_key(key, alt, true), None);
        }
        assert_eq!(clipboard_key(Key::C, SHIFT, true), None);
    }
}
