//! How lines become rows on the screen, in the columns of a fixed-width font.

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::buffer::{Buffer, Changed, TAB};

/// Columns `c` takes when it starts at `column`.
pub fn width(c: char, column: usize) -> usize {
    if c == '\t' {
        TAB - column % TAB
    } else {
        // A combining mark still has a character offset, but no cell of its own.
        c.width().unwrap_or(1)
    }
}

/// A tab has a variable advance. Emoji sequences share a single cell span.
pub fn cluster_width(unit: &str, col: usize) -> usize {
    if unit.len() == 1 {
        width(unit.as_bytes()[0] as char, col)
    } else {
        unit.width()
    }
}

// Offsets inside a cluster map to its leading edge.
pub fn column(line: &str, offset: usize) -> usize {
    let (mut at, mut col) = (0, 0);
    for unit in line.graphemes(true) {
        at += unit.chars().count();
        if at > offset {
            break;
        }
        col += cluster_width(unit, col);
    }
    col
}

fn row_text(line: &str, row: Row) -> (usize, &str) {
    let mut iter = line.char_indices();
    let start = iter.nth(row.start).map_or(line.len(), |(i, _)| i);
    let tail = &line[start..];
    let end = tail
        .char_indices()
        .nth(row.end - row.start)
        .map_or(tail.len(), |(i, _)| i);
    (start, &tail[..end])
}

/// One indivisible unit of a painted row. Syntax ranges use line-relative
/// bytes, while selections and the renderer index Unicode scalar values.
pub struct Unit<'a> {
    pub byte: usize,
    pub source: &'a str,
    pub width: usize,
}

impl Unit<'_> {
    pub fn append_to(&self, out: &mut String) {
        if self.source == "\t" {
            out.extend(std::iter::repeat_n(' ', self.width));
        } else {
            out.extend(
                self.source
                    .chars()
                    .map(|c| if c.is_control() { '\u{fffd}' } else { c }),
            );
        }
    }
}

/// Both hit testing and syntax highlighting must expand tabs identically.
pub fn units(line: &str, row: Row) -> impl Iterator<Item = Unit<'_>> {
    let (base, part) = row_text(line, row);
    let mut col = 0;
    part.grapheme_indices(true).map(move |(offset, source)| {
        let width = cluster_width(source, col);
        col += width;
        Unit {
            byte: base + offset,
            source,
            width,
        }
    })
}

/// A row of a line: the characters it holds, from `start` to `end`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Row {
    pub start: usize,
    pub end: usize,
}

// Common East Asian punctuation. This is a soft preference, so even an
// unbroken string of closing marks will make progress on a narrow display.
fn may_break(left: char, right: char) -> bool {
    !"「『（【《〈［〔｛".contains(left)
        && !"」』）】》〉］〕｝、。，．！？：；・ー々…ぁぃぅぇぉっゃゅょァィゥェォッャュョ"
            .contains(right)
}

/// Wrap at spaces first, then at the last suitable boundary. Checkpoints
/// copy the character iterator, not the unwrapped contents of a long line.
pub fn rows(line: &str, cols: Option<usize>) -> Vec<Row> {
    let Some(cols) = cols else {
        return vec![Row {
            start: 0,
            end: line.chars().count(),
        }];
    };
    let limit = cols.max(TAB);
    let mut rows = Vec::new();
    let mut it = line.graphemes(true).peekable();
    let mut start = 0;
    loop {
        let (mut column, mut at) = (0, start);
        let (mut space, mut boundary) = (None, None);
        loop {
            let Some(&c) = it.peek() else {
                rows.push(Row { start, end: at });
                return rows;
            };
            let w = cluster_width(c, column);
            if column + w > limit && at > start {
                let (end, next) = space.or(boundary).unwrap_or((at, it));
                rows.push(Row { start, end });
                start = end;
                it = next;
                break;
            }
            column += w;
            it.next();
            at += c.chars().count();
            if it.peek().is_some_and(|next| {
                may_break(
                    c.chars().next().unwrap_or(' '),
                    next.chars().next().unwrap_or(' '),
                )
            }) {
                boundary = Some((at, it.clone()));
                if c == " " || c == "\t" {
                    space = boundary.clone();
                }
            }
        }
    }
}

#[cfg(test)]
mod wrapping_tests {
    use super::*;

    fn split(line: &str, cols: usize) -> Vec<String> {
        let mut chars = line.chars();
        rows(line, Some(cols))
            .iter()
            .map(|r| chars.by_ref().take(r.end - r.start).collect())
            .collect()
    }

    #[test]
    fn east_asian_punctuation_prefers_the_word() {
        assert_eq!(split("中文。日本", 4), ["中", "文。", "日本"]);
        assert_eq!(split("文「日本」", 4), ["文", "「日", "本」"]);
        assert_eq!(split("ファイル、保存", 4), ["ファ", "イ", "ル、", "保存"]);
        assert_eq!(split("。。。", 1), ["。。", "。"]);
    }

    #[test]
    fn offsets_stay_in_characters_and_marks_do_not_consume_cells() {
        assert_eq!(split("あか\u{3099}き", 4), ["あか\u{3099}", "き"]);
        assert_eq!(split("文件\u{e0100}名", 4), ["文件\u{e0100}", "名"]);
        assert_eq!(column("a\u{301}漢", 3), 3);
        assert_eq!(column("か\u{3099}\t日", 4), 6);
        assert_eq!(rows("か\u{3099}く", None), [Row { start: 0, end: 3 }]);
    }

    #[test]
    fn no_text_lost_or_duplicated_when_wrapping() {
        for s in [
            "",
            "漢字漢字 abc\t中文。",
            "。\u{301}か\u{3099}き」",
            " \t「「「文，。ー」",
        ] {
            for n in 1..16 {
                let mut end = 0;
                for row in rows(s, Some(n)) {
                    assert_eq!(row.start, end);
                    assert!(row.end > row.start || s.is_empty());
                    end = row.end;
                }
                assert_eq!(end, s.chars().count());
                assert_eq!(split(s, n).concat(), s);
            }
        }
    }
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
        let col = column(row_text(&text, row).1, offset.saturating_sub(row.start));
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
        let mut last_base = row.start;
        for c in row_text(&text, row).1.graphemes(true) {
            let w = cluster_width(c, column);
            // The nearer side of the character.
            if column + w.div_ceil(2) > col {
                break;
            }
            if w > 0 {
                last_base = offset;
            }
            column += w;
            offset += c.chars().count();
        }
        // The end of a wrapped row is the start of the next: stay on this one.
        if offset == row.end && offset > row.start && index + 1 < rows.len() {
            offset = last_base;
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

    #[test]
    fn emoji_clicks_wrap_and_columns_agree() {
        let text = "a👩‍💻b🇪🇸";
        assert_eq!(texts(text, 4), ["a👩‍💻b", "🇪🇸"]);
        let b = Buffer::new(text);
        let mut layout = Layout::default();
        layout.update(&b, Some(4), None);
        for (pos, row, col) in [(0, 0, 0), (1, 0, 1), (4, 0, 3), (5, 1, 0), (7, 1, 2)] {
            assert_eq!(layout.place(&b, pos), (row, col));
            assert_eq!(layout.at(&b, row, col), pos);
        }
        assert_eq!(layout.at(&b, 0, 2), 4);
        assert_eq!(column("a👩‍💻\t", 5), 4);
        assert_eq!(column(text, 2), 1);
    }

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
