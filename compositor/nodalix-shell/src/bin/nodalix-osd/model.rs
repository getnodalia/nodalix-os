// SPDX-License-Identifier: GPL-3.0-or-later
//! What each media key does.

pub const SINK: &str = "@DEFAULT_AUDIO_SINK@";
pub const SOURCE: &str = "@DEFAULT_AUDIO_SOURCE@";

/// What `wpctl` is told for a word of the sound keys, one run for each list.
pub fn sound(word: &str) -> Vec<Vec<&'static str>> {
    match word {
        "volume-up" => vec![
            vec!["set-mute", SINK, "0"],
            vec!["set-volume", "-l", "1.0", SINK, "5%+"],
        ],
        "volume-down" => vec![vec!["set-volume", SINK, "5%-"]],
        "mute" => vec![vec!["set-mute", SINK, "toggle"]],
        "mic-mute" => vec![vec!["set-mute", SOURCE, "toggle"]],
        _ => Vec::new(),
    }
}

/// The next light after a step up or down, between a twentieth and all of it.
pub fn light_step(now: u32, most: u32, up: bool) -> u32 {
    let step = (most / 20).max(1);
    if up {
        now.saturating_add(step).min(most)
    } else {
        now.saturating_sub(step).max(step).min(most)
    }
}

/// Small keyboard controllers often expose just 1 or 3 steps. Larger ones
/// take about ten presses from off to full, with no minimum screen floor.
pub fn keyboard_step(word: &str, now: u32, most: u32) -> Option<u32> {
    if most == 0 {
        return None;
    }
    let now = now.min(most);
    let step = most.div_ceil(10);
    match word {
        "keyboard-up" => Some(now.saturating_add(step).min(most)),
        "keyboard-down" => Some(now.saturating_sub(step)),
        "keyboard-toggle" => Some(if now == 0 { most } else { 0 }),
        _ => None,
    }
}

/// What a player is asked over MPRIS for a playback word.
pub fn playback(word: &str) -> Option<&'static str> {
    match word {
        "play-pause" => Some("PlayPause"),
        "next" => Some("Next"),
        "previous" => Some("Previous"),
        _ => None,
    }
}

/// The player to ask: the one that is playing, or else the first.
pub fn player(players: &[(String, String)]) -> Option<&str> {
    let playing = players.iter().find(|(_, status)| status == "Playing");
    playing.or(players.first()).map(|(name, _)| name.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(word: &str) -> Vec<String> {
        sound(word).into_iter().map(|run| run.join(" ")).collect()
    }

    #[test]
    fn turning_it_up_also_ends_the_silence_and_stops_at_full() {
        assert_eq!(
            said("volume-up"),
            [
                format!("set-mute {SINK} 0"),
                format!("set-volume -l 1.0 {SINK} 5%+"),
            ]
        );
        assert_eq!(said("volume-down"), [format!("set-volume {SINK} 5%-")]);
        assert_eq!(said("mute"), [format!("set-mute {SINK} toggle")]);
        assert_eq!(said("mic-mute"), [format!("set-mute {SOURCE} toggle")]);
        assert!(said("play-pause").is_empty());
    }

    #[test]
    fn the_light_steps_and_is_never_put_out() {
        assert_eq!(light_step(500, 1000, true), 550);
        assert_eq!(light_step(500, 1000, false), 450);
        assert_eq!(light_step(990, 1000, true), 1000);
        assert_eq!(light_step(60, 1000, false), 50);
        assert_eq!(light_step(50, 1000, false), 50);
        // A light with few steps still moves.
        assert_eq!(light_step(3, 7, true), 4);
        assert_eq!(light_step(3, 7, false), 2);
        assert_eq!(light_step(1, 7, false), 1);
    }

    #[test]
    fn keyboard_steps_reach_off_and_full_without_wrapping() {
        for most in [1, 3, 10, 255, u32::MAX] {
            assert_eq!(keyboard_step("keyboard-toggle", 0, most), Some(most));
            assert_eq!(keyboard_step("keyboard-toggle", 1, most), Some(0));
            assert_eq!(keyboard_step("keyboard-down", 0, most), Some(0));
            assert_eq!(keyboard_step("keyboard-up", most, most), Some(most));
        }
        assert_eq!(keyboard_step("keyboard-up", 1, 3), Some(2));
        assert_eq!(keyboard_step("keyboard-down", 1, 3), Some(0));
        assert_eq!(keyboard_step("keyboard-up", 0, 255), Some(26));
        assert_eq!(keyboard_step("keyboard-up", 0, 0), None);
        assert_eq!(keyboard_step("light-up", 0, 3), None);
    }

    #[test]
    fn playback_goes_to_the_player_that_is_playing() {
        assert_eq!(playback("play-pause"), Some("PlayPause"));
        assert_eq!(playback("next"), Some("Next"));
        assert_eq!(playback("previous"), Some("Previous"));
        assert_eq!(playback("mute"), None);
        let all = [
            ("a".to_owned(), "Paused".to_owned()),
            ("b".to_owned(), "Playing".to_owned()),
        ];
        assert_eq!(player(&all), Some("b"));
        assert_eq!(player(&all[..1]), Some("a"));
        assert_eq!(player(&[]), None);
    }
}
