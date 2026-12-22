//! What changed between two showings of a list, so that only those rows are made again and the
//! rest, with the place scrolled to, stay as they are.

use std::ops::Range;

/// The one replacement that turns `old` into `new`: at this position, take away this many and
/// put in these of `new`. `None` when they are the same.
pub fn between<T: PartialEq>(old: &[T], new: &[T]) -> Option<(usize, usize, Range<usize>)> {
    if old == new {
        return None;
    }
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let end = old[start..]
        .iter()
        .rev()
        .zip(new[start..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    Some((start, old.len() - start - end, start..new.len() - end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_list_changes_nothing() {
        assert_eq!(between(&[1, 2, 3], &[1, 2, 3]), None);
        assert_eq!(between::<i32>(&[], &[]), None);
    }

    #[test]
    fn replaces_only_what_differs() {
        assert_eq!(between(&[1, 2, 3], &[1, 9, 3]), Some((1, 1, 1..2)));
        assert_eq!(between(&[1, 2, 3], &[0, 1, 2, 3]), Some((0, 0, 0..1)));
        assert_eq!(between(&[1, 2, 3], &[1, 3]), Some((1, 1, 1..1)));
        assert_eq!(between(&[1, 2], &[7, 8, 9]), Some((0, 2, 0..3)));
        assert_eq!(between(&[], &[5]), Some((0, 0, 0..1)));
        assert_eq!(between(&[5], &[]), Some((0, 1, 0..0)));
    }

    #[test]
    fn counts_repeated_items_once() {
        assert_eq!(between(&[1, 1], &[1, 1, 1]), Some((2, 0, 2..3)));
    }
}
