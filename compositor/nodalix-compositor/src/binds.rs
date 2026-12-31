// SPDX-License-Identifier: GPL-3.0-or-later
//! The keyboard shortcuts of the window engine, the ones Nodalix has today.

use smithay::input::keyboard::{Keysym, ModifiersState};

use crate::{
    geometry::Snap,
    overview::{Direction, Press},
    switcher,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Close,
    Minimize,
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
    Third {
        left: bool,
    },
    Corner {
        upper: bool,
    },
    Fullscreen,
    Neighbour {
        direction: Direction,
        swap: bool,
    },
    /// Automatic tiling on or off.
    Mosaic,
    /// The window in use out of the mosaic, or back in.
    Loose,
    /// Alt+Tab or Super+Tab: `held` keeps the switcher up until let go.
    SwitchWindows {
        forward: bool,
        held: Modifier,
    },
    /// A key pressed while the switcher is up.
    InSwitcher(switcher::Press),
    PreviousWorkspace,
    NextWorkspace,
    /// Direct destinations use the zero-based order shown by the workspace strip.
    GoToWorkspace(usize),
    SendToWorkspace(usize),
    /// The one just left, even if its number has changed.
    LastWorkspace,
    MoveToPreviousWorkspace,
    MoveToNextWorkspace,
    SendToScreen(Direction),
    Quit,
    Lock,
    /// A key of sound, light or playback, by its word.
    Media(&'static str),
    /// A picture of the screen.
    Capture(Shot),
}

/// Derive the next stop from this window's placement. A direction change,
/// a different layout or a floating window starts at the requested edge.
/// Try each candidate at most once and leave the client untouched if only
/// its current placement fits the available space.
pub fn third(
    current: Option<Snap>,
    left: bool,
    mut fits: impl FnMut(Snap) -> bool,
) -> Option<Snap> {
    let (edge, wide) = if left {
        (Snap::LeftThird, Snap::LeftWide)
    } else {
        (Snap::RightThird, Snap::RightWide)
    };
    let mut cycle = [edge, wide, Snap::MiddleThird];
    if let Some(position) = cycle.iter().position(|&snap| Some(snap) == current) {
        cycle.rotate_left(position + 1);
    }
    cycle
        .into_iter()
        .find(|&snap| Some(snap) != current && fits(snap))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shot {
    /// The person marks what to keep.
    Marked,
    Screens,
    /// The window in use.
    Window,
}

/// The screenshot keys, as on the desktop so far, and the ones known from macOS and Windows.
fn shot(modifier: Modifier, mods: &ModifiersState, keysym: Keysym) -> Option<Shot> {
    // With Alt held the keyboard layout calls the Print key by its older name.
    if matches!(keysym, Keysym::Print | Keysym::Sys_Req) {
        return Some(if mods.alt {
            Shot::Window
        } else if mods.shift {
            Shot::Screens
        } else {
            Shot::Marked
        });
    }
    if !modifier.held(mods) || !mods.shift || mods.ctrl {
        return None;
    }
    match keysym {
        Keysym::_3 => Some(Shot::Screens),
        Keysym::_4 | Keysym::s | Keysym::S => Some(Shot::Marked),
        _ => None,
    }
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

/// The word the screen indicator takes for a key of sound, light or playback.
pub fn media(keysym: Keysym) -> Option<&'static str> {
    Some(match keysym {
        Keysym::XF86_AudioRaiseVolume => "volume-up",
        Keysym::XF86_AudioLowerVolume => "volume-down",
        Keysym::XF86_AudioMute => "mute",
        Keysym::XF86_AudioMicMute => "mic-mute",
        Keysym::XF86_MonBrightnessUp => "light-up",
        Keysym::XF86_MonBrightnessDown => "light-down",
        Keysym::XF86_KbdBrightnessUp => "keyboard-up",
        Keysym::XF86_KbdBrightnessDown => "keyboard-down",
        Keysym::XF86_KbdLightOnOff => "keyboard-toggle",
        Keysym::XF86_AudioPlay | Keysym::XF86_AudioPause => "play-pause",
        Keysym::XF86_AudioNext => "next",
        Keysym::XF86_AudioPrev => "previous",
        _ => return None,
    })
}

/// Whether holding the key goes on doing it.
pub fn repeats(word: &str) -> bool {
    matches!(
        word,
        "volume-up" | "volume-down" | "light-up" | "light-down" | "keyboard-up" | "keyboard-down"
    )
}

/// Ctrl+Alt+F1 to F12 change console, which the keyboard layout turns into keys of their own.
pub fn console(keysym: Keysym) -> Option<Action> {
    let first = Keysym::XF86_Switch_VT_1.raw();
    let number = keysym.raw().checked_sub(first)?;
    (number < 12).then(|| Action::Console(1 + i32::try_from(number).unwrap_or_default()))
}

/// A distinct chord while the mosaic is active. Keep the existing Super
/// and Super+Ctrl arrows for manual snap and moving between displays.
pub fn neighbour(modifier: Modifier, mods: &ModifiersState, sym: Keysym) -> Option<Action> {
    if modifier != Modifier::Super
        || !mods.logo
        || !mods.alt
        || mods.ctrl
        || mods.iso_level3_shift
        || mods.iso_level5_shift
    {
        return None;
    }
    let direction = match sym {
        Keysym::Left => Direction::Left,
        Keysym::Right => Direction::Right,
        Keysym::Up => Direction::Up,
        Keysym::Down => Direction::Down,
        _ => return None,
    };
    Some(Action::Neighbour {
        direction,
        swap: mods.shift,
    })
}

/// The action of a key press, if it is a shortcut. `keysym` is the key without Shift
/// applied.
pub fn action(modifier: Modifier, mods: &ModifiersState, keysym: Keysym) -> Option<Action> {
    if mods.alt && keysym == Keysym::F4 {
        return Some(Action::Close);
    }
    // Alt+Tab switches windows wherever the other shortcuts are.
    if mods.alt && !mods.ctrl && !mods.logo && keysym == Keysym::Tab {
        return Some(Action::SwitchWindows {
            forward: !mods.shift,
            held: Modifier::Alt,
        });
    }
    if let Some(shot) = shot(modifier, mods, keysym) {
        return Some(Action::Capture(shot));
    }
    // Keep Alt+digits for applications in nested sessions, and Shift+3/4 for screenshots.
    if modifier == Modifier::Super
        && mods.logo
        && !mods.shift
        && !mods.alt
        && !mods.iso_level3_shift
        && !mods.iso_level5_shift
    {
        if keysym == Keysym::_0 && !mods.ctrl {
            return Some(Action::LastWorkspace);
        }
        if (Keysym::_1..=Keysym::_9).contains(&keysym) {
            let index = (keysym.raw() - Keysym::_1.raw()) as usize;
            return Some(if mods.ctrl {
                Action::SendToWorkspace(index)
            } else {
                Action::GoToWorkspace(index)
            });
        }
    }
    if mods.ctrl && mods.logo && !mods.shift && !mods.alt && modifier == Modifier::Super {
        return match keysym {
            Keysym::Left => Some(Action::SendToScreen(Direction::Left)),
            Keysym::Right => Some(Action::SendToScreen(Direction::Right)),
            Keysym::Up => Some(Action::SendToScreen(Direction::Up)),
            Keysym::Down => Some(Action::SendToScreen(Direction::Down)),
            _ => None,
        };
    }
    if !modifier.held(mods) || mods.ctrl {
        return None;
    }
    if mods.shift {
        return match keysym {
            Keysym::e | Keysym::E => Some(Action::Quit),
            Keysym::space => Some(Action::Loose),
            Keysym::Left | Keysym::Right
                if mods.logo != mods.alt && !mods.iso_level3_shift && !mods.iso_level5_shift =>
            {
                Some(Action::Third {
                    left: keysym == Keysym::Left,
                })
            }
            Keysym::Up | Keysym::Down => Some(Action::Corner {
                upper: keysym == Keysym::Up,
            }),
            Keysym::Page_Up => Some(Action::MoveToPreviousWorkspace),
            Keysym::Page_Down => Some(Action::MoveToNextWorkspace),
            Keysym::Tab => Some(Action::SwitchWindows {
                forward: false,
                held: modifier,
            }),
            _ => None,
        };
    }
    match keysym {
        Keysym::m | Keysym::M => Some(Action::Minimize),
        Keysym::q | Keysym::Q => Some(Action::Close),
        Keysym::f | Keysym::F => Some(Action::Fullscreen),
        Keysym::t | Keysym::T => Some(Action::Mosaic),
        Keysym::l | Keysym::L => Some(Action::Lock),
        Keysym::Return => Some(Action::Terminal),
        Keysym::space => Some(Action::Apps),
        Keysym::w | Keysym::W => Some(Action::Overview),
        Keysym::Up => Some(Action::Maximize),
        Keysym::Down => Some(Action::Restore),
        Keysym::Left => Some(Action::SnapLeft),
        Keysym::Right => Some(Action::SnapRight),
        Keysym::Tab => Some(Action::SwitchWindows {
            forward: true,
            held: modifier,
        }),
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
    fn monitor_shortcuts_leave_the_nested_desktop_and_tiling_combinations_alone() {
        let mut held = mods(true, false, false);
        held.ctrl = true;
        for (key, dir) in [
            (Keysym::Left, Direction::Left),
            (Keysym::Right, Direction::Right),
            (Keysym::Up, Direction::Up),
            (Keysym::Down, Direction::Down),
        ] {
            assert_eq!(
                action(Modifier::Super, &held, key),
                Some(Action::SendToScreen(dir))
            );
            assert_eq!(action(Modifier::Alt, &held, key), None);
        }
        held.shift = true;
        assert_eq!(action(Modifier::Super, &held, Keysym::Up), None);
        held.ctrl = false;
        assert_eq!(
            action(Modifier::Super, &held, Keysym::Up),
            Some(Action::Corner { upper: true })
        );
        held.shift = false;
        assert_eq!(
            action(Modifier::Super, &held, Keysym::Left),
            Some(Action::SnapLeft)
        );
    }

    #[test]
    fn overview_and_minimize_leave_plain_typing_alone() {
        for (key, expected) in [(Keysym::w, Action::Overview), (Keysym::m, Action::Minimize)] {
            assert_eq!(
                action(Modifier::Super, &mods(true, false, false), key),
                Some(expected)
            );
            assert_eq!(
                action(Modifier::Super, &mods(false, false, false), key),
                None
            );
        }
    }

    #[test]
    fn alt_tab_switches_windows_and_so_does_the_modifier() {
        let forward = |forward, held| Some(Action::SwitchWindows { forward, held });
        // On the real screens, where the shortcuts are on Super, Alt+Tab works too.
        assert_eq!(
            action(Modifier::Super, &mods(false, true, false), Keysym::Tab),
            forward(true, Modifier::Alt)
        );
        assert_eq!(
            action(Modifier::Super, &mods(false, true, true), Keysym::Tab),
            forward(false, Modifier::Alt)
        );
        assert_eq!(
            action(Modifier::Super, &mods(true, false, false), Keysym::Tab),
            forward(true, Modifier::Super)
        );
        assert_eq!(
            action(Modifier::Super, &mods(true, false, true), Keysym::Tab),
            forward(false, Modifier::Super)
        );
    }

    #[test]
    fn the_screenshot_keys() {
        let taken = |logo, alt, shift, key| action(Modifier::Super, &mods(logo, alt, shift), key);
        let shot = |shot| Some(Action::Capture(shot));
        assert_eq!(
            taken(false, false, false, Keysym::Print),
            shot(Shot::Marked)
        );
        assert_eq!(
            taken(false, false, true, Keysym::Print),
            shot(Shot::Screens)
        );
        assert_eq!(
            taken(false, true, false, Keysym::Sys_Req),
            shot(Shot::Window)
        );
        assert_eq!(taken(true, false, true, Keysym::_3), shot(Shot::Screens));
        assert_eq!(taken(true, false, true, Keysym::_4), shot(Shot::Marked));
        assert_eq!(taken(true, false, true, Keysym::s), shot(Shot::Marked));
        assert_eq!(taken(true, false, false, Keysym::s), None);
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
    fn thirds_cycle_per_window_and_changing_direction_restarts_at_the_edge() {
        let next = |current, left| third(current, left, |_| true).unwrap();
        for (left, edge, wide) in [
            (true, Snap::LeftThird, Snap::LeftWide),
            (false, Snap::RightThird, Snap::RightWide),
        ] {
            for start in [
                None,
                Some(Snap::Maximized),
                Some(Snap::Left),
                Some(Snap::BottomRight),
            ] {
                assert_eq!(next(start, left), edge);
            }
            assert_eq!(next(Some(edge), left), wide);
            assert_eq!(next(Some(wide), left), Snap::MiddleThird);
            assert_eq!(next(Some(Snap::MiddleThird), left), edge);
            let opposite = next(None, !left);
            assert_eq!(next(Some(edge), !left), opposite);
            assert_eq!(next(Some(wide), !left), opposite);
        }
    }

    #[test]
    fn thirds_skip_impossible_sizes_and_stop_when_nothing_else_fits() {
        let mut tried = Vec::new();
        let result = third(None, true, |snap| {
            tried.push(snap);
            snap == Snap::LeftWide
        });
        assert_eq!(tried, [Snap::LeftThird, Snap::LeftWide]);
        assert_eq!(result, Some(Snap::LeftWide));
        assert_eq!(
            third(Some(Snap::RightWide), false, |s| s == Snap::RightThird),
            Some(Snap::RightThird)
        );
        assert_eq!(
            third(Some(Snap::RightWide), false, |s| s == Snap::RightWide),
            None
        );
        tried.clear();
        assert_eq!(
            third(None, false, |snap| {
                tried.push(snap);
                false
            }),
            None
        );
        assert_eq!(
            tried,
            [Snap::RightThird, Snap::RightWide, Snap::MiddleThird]
        );
    }

    #[test]
    fn thirds_only_take_the_exact_shifted_modifier_and_horizontal_arrows() {
        for (modifier, logo, alt) in [(Modifier::Super, true, false), (Modifier::Alt, false, true)]
        {
            for (key, left, plain) in [
                (Keysym::Left, true, Action::SnapLeft),
                (Keysym::Right, false, Action::SnapRight),
            ] {
                let held = mods(logo, alt, true);
                assert_eq!(action(modifier, &held, key), Some(Action::Third { left }));
                assert_eq!(action(modifier, &mods(logo, alt, false), key), Some(plain));
                for other in [
                    mods(false, false, true),
                    mods(alt, logo, true),
                    mods(true, true, true),
                    ModifiersState { ctrl: true, ..held },
                    ModifiersState {
                        iso_level3_shift: true,
                        ..held
                    },
                    ModifiersState {
                        iso_level5_shift: true,
                        ..held
                    },
                ] {
                    assert_eq!(action(modifier, &other, key), None);
                }
            }
        }
    }

    #[test]
    fn corners_are_explicit_and_do_not_steal_plain_arrows() {
        for (modifier, logo, alt) in [(Modifier::Super, true, false), (Modifier::Alt, false, true)]
        {
            for (key, upper, plain) in [
                (Keysym::Up, true, Action::Maximize),
                (Keysym::Down, false, Action::Restore),
            ] {
                assert_eq!(
                    action(modifier, &mods(logo, alt, true), key),
                    Some(Action::Corner { upper })
                );
                assert_eq!(action(modifier, &mods(logo, alt, false), key), Some(plain));
                assert_eq!(action(modifier, &mods(false, false, true), key), None);
            }
        }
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
    fn native_digits_visit_or_send_and_zero_goes_back() {
        let visit = mods(true, false, false);
        let send = ModifiersState {
            ctrl: true,
            ..visit
        };
        for (index, key) in [
            Keysym::_1,
            Keysym::_2,
            Keysym::_3,
            Keysym::_4,
            Keysym::_5,
            Keysym::_6,
            Keysym::_7,
            Keysym::_8,
            Keysym::_9,
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(
                action(Modifier::Super, &visit, key),
                Some(Action::GoToWorkspace(index))
            );
            assert_eq!(
                action(Modifier::Super, &send, key),
                Some(Action::SendToWorkspace(index))
            );
        }
        assert_eq!(
            action(Modifier::Super, &visit, Keysym::_0),
            Some(Action::LastWorkspace)
        );
        assert_eq!(action(Modifier::Super, &send, Keysym::_0), None);
    }

    #[test]
    fn workspace_digits_leave_other_modifiers_and_nested_sessions_alone() {
        for ctrl in [false, true] {
            let held = ModifiersState {
                ctrl,
                ..mods(true, false, false)
            };
            for key in [Keysym::_0, Keysym::_1, Keysym::_9] {
                for other in [
                    ModifiersState {
                        logo: false,
                        ..held
                    },
                    ModifiersState { alt: true, ..held },
                    ModifiersState {
                        shift: true,
                        ..held
                    },
                    ModifiersState {
                        iso_level3_shift: true,
                        ..held
                    },
                    ModifiersState {
                        iso_level5_shift: true,
                        ..held
                    },
                ] {
                    assert_eq!(action(Modifier::Super, &other, key), None);
                }
                assert_eq!(action(Modifier::Alt, &held, key), None);
                let nested = ModifiersState {
                    alt: true,
                    logo: false,
                    ..held
                };
                assert_eq!(action(Modifier::Alt, &nested, key), None);
            }
        }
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
    fn the_keys_of_sound_light_and_playback_have_their_words() {
        assert_eq!(media(Keysym::XF86_AudioRaiseVolume), Some("volume-up"));
        assert_eq!(media(Keysym::XF86_AudioLowerVolume), Some("volume-down"));
        assert_eq!(media(Keysym::XF86_AudioMute), Some("mute"));
        assert_eq!(media(Keysym::XF86_AudioMicMute), Some("mic-mute"));
        assert_eq!(media(Keysym::XF86_MonBrightnessUp), Some("light-up"));
        assert_eq!(media(Keysym::XF86_MonBrightnessDown), Some("light-down"));
        assert_eq!(media(Keysym::XF86_KbdBrightnessUp), Some("keyboard-up"));
        assert_eq!(media(Keysym::XF86_KbdBrightnessDown), Some("keyboard-down"));
        assert_eq!(media(Keysym::XF86_KbdLightOnOff), Some("keyboard-toggle"));
        assert_eq!(media(Keysym::XF86_AudioPlay), Some("play-pause"));
        assert_eq!(media(Keysym::XF86_AudioNext), Some("next"));
        assert_eq!(media(Keysym::XF86_AudioPrev), Some("previous"));
        assert_eq!(media(Keysym::a), None);
    }

    #[test]
    fn only_the_steps_repeat_while_held() {
        assert!(repeats("volume-up"));
        assert!(repeats("light-down"));
        assert!(repeats("keyboard-up"));
        assert!(repeats("keyboard-down"));
        assert!(!repeats("keyboard-toggle"));
        assert!(!repeats("mute"));
        assert!(!repeats("play-pause"));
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

    #[test]
    fn mosaic_navigation_leaves_plain_arrows_altgr_and_screen_shortcuts_alone() {
        for (sym, direction) in [
            (Keysym::Left, Direction::Left),
            (Keysym::Right, Direction::Right),
            (Keysym::Up, Direction::Up),
            (Keysym::Down, Direction::Down),
        ] {
            for shift in [false, true] {
                let held = mods(true, true, shift);
                assert_eq!(
                    neighbour(Modifier::Super, &held, sym),
                    Some(Action::Neighbour {
                        direction,
                        swap: shift
                    })
                );
                assert_eq!(neighbour(Modifier::Alt, &held, sym), None);
                assert_eq!(
                    neighbour(Modifier::Super, &mods(true, false, shift), sym),
                    None
                );
                assert_eq!(
                    neighbour(
                        Modifier::Super,
                        &ModifiersState {
                            iso_level3_shift: true,
                            ..held
                        },
                        sym
                    ),
                    None
                );
                assert_eq!(
                    neighbour(Modifier::Super, &ModifiersState { ctrl: true, ..held }, sym),
                    None
                );
            }
        }
    }
}
