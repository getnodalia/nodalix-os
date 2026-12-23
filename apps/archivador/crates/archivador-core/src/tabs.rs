//! Which tab is shown after one is closed, and which comes next with the keyboard.

/// The tab to show after removing `closed` from `len` tabs while `current` was shown. Closing the
/// tab in front shows the one that takes its place (the one to its right), or the one to its left
/// when it was the last.
pub fn after_close(len: usize, closed: usize, current: usize) -> usize {
    if closed < current {
        current - 1
    } else {
        current.min(len.saturating_sub(2))
    }
}

/// The tab after (or before) `current`, going round from the end to the start.
pub fn cycle(len: usize, current: usize, forward: bool) -> usize {
    if len == 0 {
        return 0;
    }
    let step = if forward { 1 } else { len - 1 };
    (current + step) % len
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_the_tab_in_front_shows_its_right_neighbour() {
        assert_eq!(after_close(3, 1, 1), 1);
        assert_eq!(after_close(3, 0, 0), 0);
    }

    #[test]
    fn closing_the_last_tab_in_front_shows_the_one_before() {
        assert_eq!(after_close(3, 2, 2), 1);
        assert_eq!(after_close(2, 1, 1), 0);
    }

    #[test]
    fn closing_another_tab_keeps_the_same_one_in_front() {
        assert_eq!(after_close(4, 0, 2), 1);
        assert_eq!(after_close(4, 3, 1), 1);
    }

    #[test]
    fn the_keyboard_goes_round() {
        assert_eq!(cycle(3, 2, true), 0);
        assert_eq!(cycle(3, 0, false), 2);
        assert_eq!(cycle(1, 0, true), 0);
        assert_eq!(cycle(0, 0, true), 0);
    }
}
