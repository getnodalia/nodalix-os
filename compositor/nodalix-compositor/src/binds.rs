// SPDX-License-Identifier: GPL-3.0-or-later
//! The keyboard shortcuts of the window engine, the ones Nodalix has today.

use smithay::input::keyboard::{Keysym, ModifiersState};

use crate::overview::Press;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Close,
    /// Another text console, by its number.
    Console(i32),
    Terminal,
    Apps,
    /// Show or leave the overview.
    Overview,
    /// A key pressed in the overview.
    InOverview(Press),
    Maximize,
    Restore,
    SnapLeft,
    SnapRight,
    Fullscreen,
    /// Automatic tiling on or off.
    Mosaic,
    /// The window in use out of the mosaic, or back in.
    Loose,
    CycleWindows,
    PreviousWorkspace,
    NextWorkspace,
    MoveToPreviousWorkspace,
    MoveToNextWorkspace,
    Quit,
}

/// The key that the shortcuts are built on. Inside a window of another desktop the host
/// keeps Super for itself, so Alt takes its place there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modifier {
    Super,
    Alt,
}

impl Modifier {
    pub fn held(self, mods: &ModifiersState) -> bool {
        match self {
            Modifier::Super => mods.logo,
            Modifier::Alt => mods.alt,
        }
    }
}

/// Ctrl+Alt+F1 to F12 change console, which the keyboard layout turns into keys of their own.
pub fn console(keysym: Keysym) -> Option<Action> {
    let first = Keysym::XF86_Switch_VT_1.raw();
    let number = keysym.raw().checked_sub(first)?;
    (number < 12).then(|| Action::Console(1 + i32::try_from(number).unwrap_or_default()))
}

/// The action of a key press, if it is a shortcut. `keysym` is the key without Shift
/// applied.
pub fn action(modifier: Modifier, mods: &ModifiersState, keysym: Keysym) -> Option<Action> {
    if mods.alt && keysym == Keysym::F4 {
        return Some(Action::Close);
    }
    if !modifier.held(mods) || mods.ctrl {
        return None;
    }
    if mods.shift {
        return match keysym {
            Keysym::e | Keysym::E => Some(Action::Quit),
            Keysym::space => Some(Action::Loose),
            Keysym::Page_Up => Some(Action::MoveToPreviousWorkspace),
            Keysym::Page_Down => Some(Action::MoveToNextWorkspace),
            _ => None,
        };
    }
    match keysym {
        Keysym::q | Keysym::Q => Some(Action::Close),
        Keysym::f | Keysym::F => Some(Action::Fullscreen),
        Keysym::t | Keysym::T => Some(Action::Mosaic),
        Keysym::Return => Some(Action::Terminal),
        Keysym::space => Some(Action::Apps),
        Keysym::w | Keysym::W => Some(Action::Overview),
        Keysym::Up => Some(Action::Maximize),
        Keysym::Down => Some(Action::Restore),
        Keysym::Left => Some(Action::SnapLeft),
        Keysym::Right => Some(Action::SnapRight),
        Keysym::Tab => Some(Action::CycleWindows),
        Keysym::Page_Up => Some(Action::PreviousWorkspace),
        Keysym::Page_Down => Some(Action::NextWorkspace),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mods(logo: bool, alt: bool, shift: bool) -> ModifiersState {
        ModifiersState {
            logo,
            alt,
            shift,
            ..ModifiersState::default()
        }
    }

    #[test]
    fn super_q_closes_in_a_real_session() {
        assert_eq!(
            action(Modifier::Super, &mods(true, false, false), Keysym::q),
            Some(Action::Close)
        );
        assert_eq!(
            action(Modifier::Super, &mods(false, true, false), Keysym::q),
            None
        );
    }

    #[test]
    fn nested_sessions_use_alt() {
        assert_eq!(
            action(Modifier::Alt, &mods(false, true, false), Keysym::Left),
            Some(Action::SnapLeft)
        );
        assert_eq!(
            action(Modifier::Alt, &mods(true, false, false), Keysym::Left),
            None
        );
    }

    #[test]
    fn alt_f4_always_closes() {
        assert_eq!(
            action(Modifier::Super, &mods(false, true, false), Keysym::F4),
            Some(Action::Close)
        );
    }

    #[test]
    fn leaving_needs_shift() {
        assert_eq!(
            action(Modifier::Super, &mods(true, false, true), Keysym::E),
            Some(Action::Quit)
        );
        assert_eq!(
            action(Modifier::Super, &mods(true, false, false), Keysym::e),
            None
        );
    }

    #[test]
    fn page_keys_walk_the_workspaces_and_shift_takes_the_window() {
        assert_eq!(
            action(
                Modifier::Super,
                &mods(true, false, false),
                Keysym::Page_Down
            ),
            Some(Action::NextWorkspace)
        );
        assert_eq!(
            action(Modifier::Super, &mods(true, false, true), Keysym::Page_Up),
            Some(Action::MoveToPreviousWorkspace)
        );
    }

    #[test]
    fn typing_is_left_alone() {
        assert_eq!(
            action(Modifier::Super, &mods(false, false, false), Keysym::q),
            None
        );
        assert_eq!(
            action(Modifier::Super, &mods(false, false, false), Keysym::space),
            None
        );
    }

    #[test]
    fn console_keys_are_numbered_from_one() {
        assert_eq!(console(Keysym::XF86_Switch_VT_1), Some(Action::Console(1)));
        assert_eq!(
            console(Keysym::XF86_Switch_VT_12),
            Some(Action::Console(12))
        );
        assert_eq!(console(Keysym::F1), None);
    }
}
