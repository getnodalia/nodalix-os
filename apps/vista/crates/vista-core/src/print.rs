//! Where a page or a picture goes on the paper.

/// The scale and the top left corner that centre `content` on `paper`, as large as fits. It is
/// made larger than itself only when `enlarge` says so.
pub fn fit(content: (f64, f64), paper: (f64, f64), enlarge: bool) -> (f64, f64, f64) {
    let (width, height) = content;
    let mut scale = (paper.0 / width).min(paper.1 / height);
    if !scale.is_finite() || (!enlarge && scale > 1.0) {
        scale = 1.0;
    }
    (
        scale,
        (paper.0 - width * scale) / 2.0,
        (paper.1 - height * scale) / 2.0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_too_big_shrinks_and_sits_in_the_middle() {
        assert_eq!(fit((200.0, 100.0), (100.0, 100.0), false), (0.5, 0.0, 25.0));
        assert_eq!(fit((100.0, 400.0), (100.0, 100.0), true), (0.25, 37.5, 0.0));
    }

    #[test]
    fn a_small_picture_keeps_its_size_and_a_page_fills_the_paper() {
        assert_eq!(fit((50.0, 50.0), (100.0, 100.0), false), (1.0, 25.0, 25.0));
        assert_eq!(fit((50.0, 50.0), (100.0, 100.0), true), (2.0, 0.0, 0.0));
    }

    #[test]
    fn nothing_to_fit_is_not_a_division_by_zero() {
        assert_eq!(fit((0.0, 0.0), (100.0, 100.0), true), (1.0, 50.0, 50.0));
    }
}
