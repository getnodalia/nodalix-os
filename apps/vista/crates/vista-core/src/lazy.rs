//! Which pages of a long document are worth drawing, so that opening it draws the few pages in
//! view and not the couple of hundred rows the list holds.

/// Pages drawn either side of the ones showing, so that a scroll lands on a drawn page.
const AHEAD: i32 = 2;
/// Pages this close to the ones showing keep their picture. Farther ones give it back.
const KEEP: i32 = 6;

/// The page to draw next, given the pages `showing` and those still `undrawn`: what is showing
/// first, from the top, then the nearest to it, the one after before the one before. `None` when
/// there is nothing close enough to be worth drawing.
pub fn next(showing: &[i32], undrawn: &[i32]) -> Option<i32> {
    let (&first, &last) = (showing.iter().min()?, showing.iter().max()?);
    undrawn
        .iter()
        .map(|&page| (away(page, first, last), page < first, page))
        .filter(|&(away, ..)| away <= AHEAD)
        .min()
        .map(|(.., page)| page)
}

/// Whether a drawn page is close enough to what is showing to keep its picture.
pub fn keep(page: i32, showing: &[i32]) -> bool {
    match (showing.iter().min(), showing.iter().max()) {
        (Some(&first), Some(&last)) => away(page, first, last) <= KEEP,
        _ => true,
    }
}

/// How many pages `page` is from the run `first..=last`.
fn away(page: i32, first: i32, last: i32) -> i32 {
    (first - page).max(page - last).max(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_what_is_showing_first_from_the_top() {
        assert_eq!(next(&[5, 4], &[3, 5, 4, 6]), Some(4));
        assert_eq!(next(&[4, 5], &[3, 6, 5]), Some(5));
    }

    #[test]
    fn then_draws_the_nearest_page_the_one_after_first() {
        assert_eq!(next(&[4, 5], &[3, 7, 6]), Some(6));
        assert_eq!(next(&[4, 5], &[3, 7]), Some(3));
        assert_eq!(next(&[4, 5], &[7]), Some(7));
    }

    #[test]
    fn leaves_pages_far_from_what_is_showing_alone() {
        assert_eq!(next(&[4, 5], &[1, 8, 200]), None);
        // Before anything has been laid out there is nothing to draw.
        assert_eq!(next(&[], &[0, 1]), None);
    }

    #[test]
    fn keeps_pictures_close_to_what_is_showing_and_gives_back_the_rest() {
        assert!(keep(10, &[4]));
        assert!(!keep(11, &[4]));
        assert!(keep(0, &[6, 7]));
        assert!(!keep(0, &[7, 8]));
        // Between two layouts nothing is showing: keep what there is.
        assert!(keep(150, &[]));
    }
}
