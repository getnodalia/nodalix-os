//! How lines become rows on the screen, in the columns of a fixed-width font.

use unicode_width::UnicodeWidthChar;

use crate::buffer::{Buffer, Changed, TAB};

/// Columns `c` takes when it starts at `column`.
pub fn width(c: char, column: usize) -> usize {
    if c == '\t' {
        TAB - column % TAB
    } else {
        // What has no width of its own is still given a column, so it can be reached.
        c.width().unwrap_or(1).max(1)
    }
}

/// The column the character at `offset` starts at.
pub fn column(line: &str, offset: usize) -> usize {
    line.chars()
        .take(offset)
        .fold(0, |col, c| col + width(c, col))
}

/// A row of a line: the characters it holds, from `start` to `end`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Row {
    pub start: usize,
    pub end: usize,
}

/// The rows of a line in `cols` columns, broken after a space when there is one; one row when
/// lines are not wrapped.
pub fn rows(line: &str, cols: Option<usize>) -> Vec<Row> {
    let mut rows = Vec::new();
    let (mut start, mut column, mut after_space) = (0, 0, None);
    let mut count = 0;
    let chars: Vec<char> = line.chars().collect();
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        let w = width(c, column);
        if cols.is_some_and(|cols| column + w > cols.max(TAB)) && at > start {
            let end = after_space.filter(|end| *end > start).unwrap_or(at);
            rows.push(Row { start, end });
            start = end;
            at = end;
            column = 0;
            after_space = None;
            continue;
        }
        column += w;
        at += 1;
        if c == ' ' || c == '\t' {
            after_space = Some(at);
        }
        count = at;
    }
    rows.push(Row { start, end: count });
    rows
}

/// How many rows and columns each line takes, kept up to date as the text changes.
#[derive(Default)]
pub struct Layout {
    cols: Option<usize>,
    /// Rows and columns of each line.
    lines: Vec<(u32, u32)>,
    /// The row each line starts at, and at the end the number of rows.
    starts: Vec<u32>,
    widest: u32,
}

fn measure(line: &str, cols: Option<usize>) -> (u32, u32) {
    let rows = rows(line, cols).len() as u32;
    let wide = if cols.is_none() {
        column(line, usize::MAX) as u32
    } else {
        0
    };
    (rows, wide)
}

impl Layout {
    /// Brings it up to date: lines are wrapped at `cols`, and `changed` says which are new.
    pub fn update(&mut self, buffer: &Buffer, cols: Option<usize>, changed: Option<Changed>) {
        let count = buffer.lines();
        let all = self.lines.is_empty() || self.cols != cols;
        if !all && changed.is_none() {
            return;
        }
        let measured = |from: usize, to: usize| {
            (from..to)
                .map(|at| measure(&buffer.line(at), cols))
                .collect::<Vec<_>>()
        };
        match changed {
            Some(changed) if !all => {
                let first = changed.first.min(self.lines.len()).min(count);
                let tail = changed
                    .tail
                    .min(self.lines.len() - first)
                    .min(count - first);
                let new = measured(first, count - tail);
                self.lines.splice(first..self.lines.len() - tail, new);
            }
            _ => self.lines = measured(0, count),
        }
        self.cols = cols;
        self.starts.clear();
        self.starts.reserve(self.lines.len() + 1);
        let mut row = 0;
        self.widest = 0;
        for &(rows, wide) in &self.lines {
            self.starts.push(row);
            row += rows;
            self.widest = self.widest.max(wide);
        }
        self.starts.push(row);
    }

    /// The columns lines are wrapped at, if they are.
    pub fn cols(&self) -> Option<usize> {
        self.cols
    }

    pub fn total(&self) -> usize {
        self.starts.last().map_or(1, |r| *r as usize)
    }

    /// Columns of the longest line, when lines are not wrapped.
    pub fn widest(&self) -> usize {
        self.widest as usize
    }

    pub fn first_row(&self, line: usize) -> usize {
        self.starts.get(line).map_or(0, |r| *r as usize)
    }

    /// The line a row belongs to, and which of its rows it is.
    pub fn line_at(&self, row: usize) -> (usize, usize) {
        let row = row.min(self.total().saturating_sub(1));
        let line = self
            .starts
            .partition_point(|start| *start as usize <= row)
            .saturating_sub(1)
            .min(self.lines.len().saturating_sub(1));
        (line, row - self.first_row(line))
    }

    /// The row and column of a position.
    pub fn place(&self, buffer: &Buffer, pos: usize) -> (usize, usize) {
        let line = buffer.line_of(pos);
        let text = buffer.line(line);
        let offset = pos - buffer.line_start(line);
        let rows = rows(&text, self.cols);
        let index = rows
            .iter()
            .position(|r| offset < r.end)
            .unwrap_or(rows.len() - 1);
        let row = rows[index];
        let col = text
            .chars()
            .skip(row.start)
            .take(offset.saturating_sub(row.start))
            .fold(0, |col, c| col + width(c, col));
        (self.first_row(line) + index, col)
    }

    /// The position nearest to a row and column.
    pub fn at(&self, buffer: &Buffer, row: usize, col: usize) -> usize {
        let (line, index) = self.line_at(row);
        let text = buffer.line(line);
        let rows = rows(&text, self.cols);
        let row = rows[index.min(rows.len() - 1)];
        let mut column = 0;
        let mut offset = row.start;
        for c in text.chars().skip(row.start).take(row.end - row.start) {
            let w = width(c, column);
            // The nearer side of the character.
            if column + w.div_ceil(2) > col {
                break;
            }
            column += w;
            offset += 1;
        }
        // The end of a wrapped row is the start of the next: stay on this one.
        if offset == row.end && offset > row.start && index + 1 < rows.len() {
            offset -= 1;
        }
        buffer.line_start(line) + offset
    }

    /// Up and down, keeping the column.
    pub fn vertical(&self, buffer: &mut Buffer, by: isize, extend: bool) {
        let head = buffer.selection().head;
        let (row, col) = self.place(buffer, head);
        let goal = buffer.goal.unwrap_or(col);
        let to = row as isize + by;
        let pos = if to < 0 {
            0
        } else if to as usize >= self.total() {
            buffer.len()
        } else {
            self.at(buffer, to as usize, goal)
        };
        let anchor = if extend {
            buffer.selection().anchor
        } else {
            pos
        };
        buffer.select(anchor, pos);
        buffer.goal = Some(goal);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::Kind;

    fn texts(line: &str, cols: usize) -> Vec<String> {
        rows(line, Some(cols))
            .iter()
            .map(|r| line.chars().skip(r.start).take(r.end - r.start).collect())
            .collect()
    }

    #[test]
    fn lines_break_after_spaces_or_where_they_must() {
        assert_eq!(texts("one two three", 8), ["one two ", "three"]);
        assert_eq!(texts("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(texts("", 4), [""]);
        assert_eq!(texts("ab 漢字漢字", 6), ["ab ", "漢字漢", "字"]);
        assert_eq!(column("\ta漢b", 3), 7);
    }

    #[test]
    fn rows_and_positions_go_both_ways() {
        let buffer = Buffer::new("one two three\n\nxy");
        let mut layout = Layout::default();
        layout.update(&buffer, Some(8), None);
        assert_eq!(layout.total(), 4);
        assert_eq!(layout.line_at(1), (0, 1));
        assert_eq!(layout.line_at(3), (2, 0));
        assert_eq!(layout.place(&buffer, 10), (1, 2));
        assert_eq!(layout.at(&buffer, 1, 2), 10);
        assert_eq!(layout.at(&buffer, 0, 40), 7);
        assert_eq!(layout.at(&buffer, 3, 40), buffer.len());
    }

    #[test]
    fn up_and_down_keep_the_column() {
        let mut buffer = Buffer::new("abcdef\nab\nabcdef");
        let mut layout = Layout::default();
        layout.update(&buffer, None, None);
        assert_eq!(layout.widest(), 6);
        buffer.select(5, 5);
        layout.vertical(&mut buffer, 1, false);
        assert_eq!(buffer.selection().head, 9);
        layout.vertical(&mut buffer, 1, false);
        assert_eq!(buffer.selection().head, 15);
        layout.vertical(&mut buffer, -5, true);
        assert_eq!(buffer.selection().range(), 0..15);
    }

    #[test]
    fn only_what_changed_is_measured_again() {
        let mut buffer = Buffer::new("a\nb\nc");
        let mut layout = Layout::default();
        layout.update(&buffer, Some(4), None);
        buffer.take_changed();
        buffer.select(2, 3);
        buffer.insert("12345678\nz", Kind::Other);
        let changed = buffer.take_changed();
        layout.update(&buffer, Some(4), changed);
        assert_eq!(layout.total(), 5);
        assert_eq!(layout.line_at(3), (2, 0));
        buffer.undo();
        let changed = buffer.take_changed();
        layout.update(&buffer, Some(4), changed);
        assert_eq!(layout.total(), 3);
    }
}
