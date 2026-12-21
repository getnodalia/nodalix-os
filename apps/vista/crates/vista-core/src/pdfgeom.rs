//! The geometry of a PDF page, without poppler or GTK: rectangles in points, the flip between the
//! page's own coordinates (the origin at the bottom left, as the file says) and the ones the
//! screen uses (the origin at the top left), and the walk through a list of search results.

/// A rectangle in points. `x1 <= x2` and `y1 <= y2` always hold, whichever way it was drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
}

impl Rect {
    /// The rectangle with these two corners, in any order.
    pub fn from_corners(a: (f64, f64), b: (f64, f64)) -> Self {
        Self {
            x1: a.0.min(b.0),
            y1: a.1.min(b.1),
            x2: a.0.max(b.0),
            y2: a.1.max(b.1),
        }
    }

    pub fn width(&self) -> f64 {
        self.x2 - self.x1
    }

    pub fn height(&self) -> f64 {
        self.y2 - self.y1
    }

    pub fn contains(&self, x: f64, y: f64) -> bool {
        (self.x1..=self.x2).contains(&x) && (self.y1..=self.y2).contains(&y)
    }

    /// The same rectangle seen from the other edge: the page is `page_height` points tall and
    /// the y axis runs the other way.
    pub fn flipped(&self, page_height: f64) -> Self {
        Self {
            x1: self.x1,
            y1: page_height - self.y2,
            x2: self.x2,
            y2: page_height - self.y1,
        }
    }

    pub fn scaled(&self, by: f64) -> Self {
        Self {
            x1: self.x1 * by,
            y1: self.y1 * by,
            x2: self.x2 * by,
            y2: self.y2 * by,
        }
    }

    /// The smallest rectangle that holds both.
    pub fn union(&self, other: &Self) -> Self {
        Self {
            x1: self.x1.min(other.x1),
            y1: self.y1.min(other.y1),
            x2: self.x2.max(other.x2),
            y2: self.y2.max(other.y2),
        }
    }

    /// The rectangle grown by `by` on every side.
    pub fn grown(&self, by: f64) -> Self {
        Self {
            x1: self.x1 - by,
            y1: self.y1 - by,
            x2: self.x2 + by,
            y2: self.y2 + by,
        }
    }
}

/// The four corners a highlight, underline or strike-through is made of, in the order PDF
/// readers write them: top left, top right, bottom left, bottom right. `r` is in the page's own
/// coordinates (the y axis runs up).
pub fn quad_points(r: &Rect) -> [(f64, f64); 4] {
    [(r.x1, r.y2), (r.x2, r.y2), (r.x1, r.y1), (r.x2, r.y1)]
}

/// The rectangles of a selection joined line by line. The selection of a few words comes as one
/// rectangle per word; an annotation wants one per line. Rectangles that share a line (their
/// heights overlap by more than half) and touch or nearly touch are joined.
pub fn join_lines(rects: &[Rect]) -> Vec<Rect> {
    let mut sorted: Vec<Rect> = rects
        .iter()
        .copied()
        .filter(|r| r.width() > 0.0 && r.height() > 0.0)
        .collect();
    sorted.sort_by(|a, b| a.y1.total_cmp(&b.y1).then(a.x1.total_cmp(&b.x1)));
    let mut lines: Vec<Rect> = Vec::new();
    for rect in sorted {
        let joined = lines.iter_mut().find(|line| {
            let overlap = line.y2.min(rect.y2) - line.y1.max(rect.y1);
            let shorter = line.height().min(rect.height());
            // A gap of up to a third of the line's height is a space between words.
            overlap > shorter / 2.0
                && rect.x1 <= line.x2 + line.height() / 3.0
                && rect.x2 >= line.x1 - line.height() / 3.0
        });
        match joined {
            Some(line) => *line = line.union(&rect),
            None => lines.push(rect),
        }
    }
    lines.sort_by(|a, b| a.y1.total_cmp(&b.y1).then(a.x1.total_cmp(&b.x1)));
    lines
}

/// Where the search results are and which one is showing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cursor {
    len: usize,
    at: Option<usize>,
}

impl Cursor {
    pub fn new(len: usize) -> Self {
        Self { len, at: None }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The result showing, from 0.
    pub fn at(&self) -> Option<usize> {
        self.at
    }

    /// More results arrived.
    pub fn grow(&mut self, len: usize) {
        self.len = len;
    }

    pub fn set(&mut self, at: usize) {
        self.at = (at < self.len).then_some(at);
    }

    /// The next result, from the last one back to the first.
    pub fn forward(&mut self) -> Option<usize> {
        if self.len == 0 {
            return None;
        }
        self.at = Some(self.at.map_or(0, |a| (a + 1) % self.len));
        self.at
    }

    /// The one before, from the first one round to the last.
    pub fn back(&mut self) -> Option<usize> {
        if self.len == 0 {
            return None;
        }
        self.at = Some(
            self.at
                .map_or(self.len - 1, |a| (a + self.len - 1) % self.len),
        );
        self.at
    }
}

/// The index, among results sorted by page, of the first one on `page` or after it; the first
/// result when none is that far on.
pub fn first_from(pages: &[i32], page: i32) -> Option<usize> {
    if pages.is_empty() {
        return None;
    }
    Some(pages.iter().position(|p| *p >= page).unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x1: f64, y1: f64, x2: f64, y2: f64) -> Rect {
        Rect { x1, y1, x2, y2 }
    }

    #[test]
    fn a_rectangle_is_the_same_whichever_way_it_was_drawn() {
        let want = r(1.0, 2.0, 5.0, 8.0);
        assert_eq!(Rect::from_corners((1.0, 2.0), (5.0, 8.0)), want);
        assert_eq!(Rect::from_corners((5.0, 8.0), (1.0, 2.0)), want);
        assert_eq!(Rect::from_corners((5.0, 2.0), (1.0, 8.0)), want);
    }

    #[test]
    fn flipping_twice_gives_the_rectangle_back() {
        let a = r(10.0, 20.0, 50.0, 40.0);
        let f = a.flipped(792.0);
        assert_eq!(f, r(10.0, 752.0, 50.0, 772.0));
        assert_eq!(f.flipped(792.0), a);
        assert!(f.y1 <= f.y2);
    }

    #[test]
    fn corners_come_in_the_order_readers_expect() {
        let q = quad_points(&r(1.0, 2.0, 3.0, 4.0));
        assert_eq!(q, [(1.0, 4.0), (3.0, 4.0), (1.0, 2.0), (3.0, 2.0)]);
    }

    #[test]
    fn words_on_one_line_become_one_rectangle() {
        let words = [
            r(10.0, 100.0, 40.0, 112.0),
            r(44.0, 100.0, 80.0, 112.5),
            r(84.0, 100.5, 120.0, 112.0),
        ];
        assert_eq!(join_lines(&words), vec![r(10.0, 100.0, 120.0, 112.5)]);
    }

    #[test]
    fn lines_stay_apart_and_come_out_top_to_bottom() {
        let words = [
            r(10.0, 130.0, 60.0, 142.0),
            r(10.0, 100.0, 60.0, 112.0),
            r(63.0, 100.0, 90.0, 112.0),
        ];
        assert_eq!(
            join_lines(&words),
            vec![r(10.0, 100.0, 90.0, 112.0), r(10.0, 130.0, 60.0, 142.0)]
        );
    }

    #[test]
    fn a_far_gap_on_a_line_is_not_bridged() {
        let words = [r(10.0, 100.0, 40.0, 112.0), r(300.0, 100.0, 340.0, 112.0)];
        assert_eq!(join_lines(&words).len(), 2);
    }

    #[test]
    fn empty_rectangles_are_dropped() {
        assert!(join_lines(&[r(1.0, 1.0, 1.0, 9.0), r(1.0, 1.0, 9.0, 1.0)]).is_empty());
        assert!(join_lines(&[]).is_empty());
    }

    #[test]
    fn the_cursor_walks_round() {
        let mut c = Cursor::new(3);
        assert_eq!(c.at(), None);
        assert_eq!(c.forward(), Some(0));
        assert_eq!(c.forward(), Some(1));
        assert_eq!(c.forward(), Some(2));
        assert_eq!(c.forward(), Some(0));
        assert_eq!(c.back(), Some(2));
        assert_eq!(c.back(), Some(1));
    }

    #[test]
    fn going_back_from_nowhere_lands_on_the_last() {
        let mut c = Cursor::new(4);
        assert_eq!(c.back(), Some(3));
    }

    #[test]
    fn an_empty_cursor_goes_nowhere() {
        let mut c = Cursor::new(0);
        assert!(c.is_empty());
        assert_eq!(c.forward(), None);
        assert_eq!(c.back(), None);
        c.set(0);
        assert_eq!(c.at(), None);
    }

    #[test]
    fn the_first_result_from_a_page_on() {
        assert_eq!(first_from(&[1, 1, 3, 5], 1), Some(0));
        assert_eq!(first_from(&[1, 1, 3, 5], 2), Some(2));
        assert_eq!(first_from(&[1, 1, 3, 5], 6), Some(0));
        assert_eq!(first_from(&[], 1), None);
    }

    #[test]
    fn a_point_inside_and_one_outside() {
        let a = r(0.0, 0.0, 10.0, 10.0);
        assert!(a.contains(5.0, 5.0));
        assert!(a.contains(10.0, 0.0));
        assert!(!a.contains(10.1, 5.0));
        assert_eq!(a.grown(1.0), r(-1.0, -1.0, 11.0, 11.0));
        assert_eq!(a.scaled(2.0), r(0.0, 0.0, 20.0, 20.0));
    }
}
