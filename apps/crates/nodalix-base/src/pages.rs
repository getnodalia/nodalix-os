//! Cutting a long text into printed pages.

use std::ops::Range;

/// Which lines go on each page, given how tall each is and how tall the page is. A line taller
/// than the page gets one of its own; no lines make one empty page.
pub fn page_breaks(heights: &[f64], page: f64) -> Vec<Range<usize>> {
    let mut pages = Vec::new();
    let (mut start, mut used) = (0, 0.0);
    for (at, height) in heights.iter().enumerate() {
        if at > start && used + height > page {
            pages.push(start..at);
            (start, used) = (at, 0.0);
        }
        used += height;
    }
    pages.push(start..heights.len());
    pages
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_fill_a_page_before_the_next_starts() {
        assert_eq!(page_breaks(&[10.0; 5], 25.0), [0..2, 2..4, 4..5]);
        assert_eq!(page_breaks(&[10.0; 4], 40.0).len(), 1);
    }

    #[test]
    fn a_line_too_tall_has_its_own_page_and_nothing_is_one_page() {
        assert_eq!(page_breaks(&[10.0, 90.0, 10.0], 50.0), [0..1, 1..2, 2..3]);
        assert_eq!(page_breaks(&[], 50.0).len(), 1);
    }
}
