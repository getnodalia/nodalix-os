// SPDX-License-Identifier: GPL-3.0-or-later
//! Local bindings for the overview. Normal desktop shortcuts keep precedence.

use super::{Action, Keysym, Press};
use smithay::input::keyboard::ModifiersState;

/// A repeated press must not move the next window after a send, toggle a
/// mark twice or bounce between desktops. Navigation keeps its normal repeat.
pub(super) fn action(
    global: Option<Action>,
    raw: Keysym,
    sym: Keysym,
    mods: &ModifiersState,
    first: bool,
) -> Option<Action> {
    match global {
        Some(
            Action::GoToWorkspace(_)
            | Action::SendToWorkspace(_)
            | Action::LastWorkspace
            | Action::MoveToNextWorkspace
            | Action::MoveToPreviousWorkspace,
        ) => global.filter(|_| first),
        Some(_) => global,
        None => {
            if let Some(press) = local(raw, sym, mods) {
                return first.then_some(Action::InOverview(press));
            }
            Press::of(sym, mods.shift)
                .filter(|press| first || !matches!(press, Press::SendNext | Press::SendPrevious))
                .map(Action::InOverview)
        }
    }
}

fn local(raw: Keysym, sym: Keysym, mods: &ModifiersState) -> Option<Press> {
    if mods.alt || mods.logo || mods.iso_level3_shift || mods.iso_level5_shift {
        return None;
    }
    if mods.ctrl {
        return (!mods.shift && matches!(raw, Keysym::a | Keysym::A)).then_some(Press::MarkAll);
    }
    if !mods.shift && matches!(raw, Keysym::m | Keysym::M) {
        return Some(Press::ToggleMark);
    }
    // Shift+1 may produce punctuation. Keypad keys can instead report
    // navigation symbols when Shift temporarily reverses Num Lock.
    let number = if (Keysym::_0..=Keysym::_9).contains(&raw) {
        raw.raw() - Keysym::_0.raw()
    } else if (Keysym::KP_0..=Keysym::KP_9).contains(&sym) {
        sym.raw() - Keysym::KP_0.raw()
    } else if mods.num_lock && mods.shift {
        match raw {
            Keysym::KP_End => 1,
            Keysym::KP_Down => 2,
            Keysym::KP_Page_Down => 3,
            Keysym::KP_Left => 4,
            Keysym::KP_Begin => 5,
            Keysym::KP_Right => 6,
            Keysym::KP_Home => 7,
            Keysym::KP_Up => 8,
            Keysym::KP_Page_Up => 9,
            _ => return None,
        }
    } else {
        return None;
    };
    match number {
        0 => (!mods.shift).then_some(Press::Back),
        n if mods.shift => Some(Press::SendMarked(n as usize - 1)),
        n => Some(Press::Visit(n as usize - 1)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binds::{Modifier, Shot, action as shortcut};

    #[test]
    fn digits_use_unshifted_positions_and_a_zero_based_strip() {
        let plain = ModifiersState::default();
        let shift = ModifiersState {
            shift: true,
            ..plain
        };
        assert_eq!(local(Keysym::_0, Keysym::_0, &plain), Some(Press::Back));
        assert_eq!(local(Keysym::_0, Keysym::equal, &shift), None);
        for i in 0..9 {
            let digit = Keysym::new(Keysym::_1.raw() + i);
            let keypad = Keysym::new(Keysym::KP_1.raw() + i);
            let visit = Some(Press::Visit(i as usize));
            let send = Some(Press::SendMarked(i as usize));
            assert_eq!(local(digit, digit, &plain), visit);
            assert_eq!(local(digit, Keysym::exclam, &shift), send);
            assert_eq!(local(keypad, keypad, &plain), visit);
            assert_eq!(local(keypad, keypad, &shift), send);
        }
        let keypad = ModifiersState {
            num_lock: true,
            ..shift
        };
        assert_eq!(
            local(Keysym::KP_End, Keysym::KP_1, &plain),
            Some(Press::Visit(0))
        );
        assert_eq!(
            local(Keysym::KP_End, Keysym::KP_End, &keypad),
            Some(Press::SendMarked(0))
        );
        assert_eq!(local(Keysym::KP_End, Keysym::KP_End, &shift), None);
        assert_eq!(
            local(Keysym::KP_Insert, Keysym::KP_0, &plain),
            Some(Press::Back)
        );
    }

    #[test]
    fn marking_and_sending_are_one_shot_but_arrows_still_repeat() {
        let plain = ModifiersState::default();
        let ctrl = ModifiersState {
            ctrl: true,
            ..plain
        };
        let shift = ModifiersState {
            shift: true,
            ..plain
        };
        for (raw, sym, held, press) in [
            (Keysym::m, Keysym::M, plain, Press::ToggleMark),
            (Keysym::a, Keysym::A, ctrl, Press::MarkAll),
            (Keysym::_4, Keysym::dollar, shift, Press::SendMarked(3)),
            (Keysym::_0, Keysym::_0, plain, Press::Back),
        ] {
            assert_eq!(
                action(None, raw, sym, &held, true),
                Some(Action::InOverview(press))
            );
            assert_eq!(action(None, raw, sym, &held, false), None);
        }
        assert_eq!(
            action(None, Keysym::Right, Keysym::Right, &plain, false),
            Some(Action::InOverview(Press::Select(
                crate::overview::Direction::Right
            )))
        );
        for held in [
            ctrl,
            ModifiersState { alt: true, ..plain },
            ModifiersState {
                iso_level3_shift: true,
                ..plain
            },
            ModifiersState {
                iso_level5_shift: true,
                ..plain
            },
        ] {
            assert_eq!(local(Keysym::m, Keysym::m, &held), None);
            assert_eq!(local(Keysym::_1, Keysym::_1, &held), None);
        }
    }

    #[test]
    fn desktop_shortcuts_have_priority_and_do_not_repeat_transfers() {
        let logo = ModifiersState {
            logo: true,
            ..Default::default()
        };
        let send = ModifiersState { ctrl: true, ..logo };
        let shot = ModifiersState {
            shift: true,
            ..logo
        };
        for (key, held, expected) in [
            (Keysym::_1, logo, Action::GoToWorkspace(0)),
            (Keysym::_7, send, Action::SendToWorkspace(6)),
            (Keysym::_0, logo, Action::LastWorkspace),
        ] {
            let global = shortcut(Modifier::Super, &held, key);
            assert_eq!(action(global, key, key, &held, true), Some(expected));
            assert_eq!(action(global, key, key, &held, false), None);
        }
        let shift = ModifiersState {
            shift: true,
            ..Default::default()
        };
        for key in [Keysym::Page_Up, Keysym::Page_Down] {
            assert!(action(None, key, key, &shift, true).is_some());
            assert!(action(None, key, key, &shift, false).is_none());
            let global = shortcut(Modifier::Super, &shot, key);
            assert!(action(global, key, key, &shot, false).is_none());
        }
        let capture = shortcut(Modifier::Super, &shot, Keysym::_3);
        assert_eq!(
            action(capture, Keysym::_3, Keysym::numbersign, &shot, true),
            Some(Action::Capture(Shot::Screens))
        );
    }
}
