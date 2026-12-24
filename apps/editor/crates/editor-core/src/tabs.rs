//! Which tab is showing after one is closed or stepped past.

/// The tab to show, among those left, after closing `closed` of `count` tabs while `active` was
/// showing. `None` when it was the last one.
pub fn after_close(count: usize, active: usize, closed: usize) -> Option<usize> {
    if count < 2 {
        return None;
    }
    Some(
        if closed < active || (closed == active && closed + 1 == count) {
            active - 1
        } else {
            active
        },
    )
}

/// The tab `by` places from `active`, going round at the ends.
pub fn step(count: usize, active: usize, by: isize) -> usize {
    if count == 0 {
        return 0;
    }
    (active as isize + by).rem_euclid(count as isize) as usize
}

/// The number for a new empty file: the lowest, from 1, that no open one has.
pub fn free_number(used: &[usize]) -> usize {
    (1..).find(|n| !used.contains(n)).unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_the_one_showing_shows_the_next_or_the_one_before() {
        assert_eq!(after_close(3, 1, 1), Some(1));
        assert_eq!(after_close(3, 2, 2), Some(1));
        assert_eq!(after_close(3, 0, 0), Some(0));
    }

    #[test]
    fn closing_another_keeps_the_one_showing() {
        assert_eq!(after_close(3, 2, 0), Some(1));
        assert_eq!(after_close(3, 0, 2), Some(0));
    }

    #[test]
    fn closing_the_last_one_leaves_none() {
        assert_eq!(after_close(1, 0, 0), None);
    }

    #[test]
    fn a_new_file_takes_the_lowest_free_number() {
        assert_eq!(free_number(&[]), 1);
        assert_eq!(free_number(&[1, 2]), 3);
        assert_eq!(free_number(&[3, 1]), 2);
        assert_eq!(free_number(&[2]), 1);
    }

    #[test]
    fn stepping_goes_round() {
        assert_eq!(step(3, 2, 1), 0);
        assert_eq!(step(3, 0, -1), 2);
        assert_eq!(step(1, 0, 1), 0);
        assert_eq!(step(0, 0, 1), 0);
    }
}
