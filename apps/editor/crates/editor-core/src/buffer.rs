//! The text being edited: a rope, the selection, undo and searching. Positions are counted in
//! characters.

use std::ops::Range;

use ropey::Rope;
use unicode_segmentation::GraphemeCursor;

/// Columns from one tab stop to the next.
pub const TAB: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Selection {
    /// Where it was started.
    pub anchor: usize,
    /// Where the cursor is.
    pub head: usize,
}

impl Selection {
    pub fn at(pos: usize) -> Self {
        Self {
            anchor: pos,
            head: pos,
        }
    }

    pub fn range(self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    pub fn is_empty(self) -> bool {
        self.anchor == self.head
    }
}

/// How an edit may join the one before it, so that undo takes back a word and not a letter.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Typing,
    Erasing,
    Other,
}

/// Where the cursor is taken.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Move {
    Left,
    Right,
    WordLeft,
    WordRight,
    /// To the first thing written on the line, and from there to its very start.
    LineStart,
    LineEnd,
    Start,
    End,
}

/// Which lines differ since last asked: the first one, and how many at the end are as they were.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Changed {
    pub first: usize,
    pub tail: usize,
}

struct Step {
    at: usize,
    removed: String,
    added: String,
}

struct Group {
    steps: Vec<Step>,
    before: Selection,
    after: Selection,
    kind: Kind,
    /// Tells the states of the text apart, to know whether it is as it was saved.
    state: u64,
}

pub struct Buffer {
    rope: Rope,
    selection: Selection,
    undo: Vec<Group>,
    redo: Vec<Group>,
    states: u64,
    saved: u64,
    changed: Option<Changed>,
    /// The column moving up and down tries to keep.
    pub goal: Option<usize>,
    /// Counts every change to the text.
    version: u64,
}

impl Default for Buffer {
    fn default() -> Self {
        Self::new("")
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Space,
    Word,
    Punctuation,
}

fn class(c: char) -> Class {
    if c.is_whitespace() {
        Class::Space
    } else if c.is_alphanumeric() || c == '_' {
        Class::Word
    } else {
        Class::Punctuation
    }
}

impl Buffer {
    pub fn new(text: &str) -> Self {
        Self {
            rope: Rope::from_str(text),
            selection: Selection::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            states: 0,
            saved: 0,
            changed: None,
            goal: None,
            version: 0,
        }
    }

    pub fn rope(&self) -> &Rope {
        &self.rope
    }

    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    pub fn len(&self) -> usize {
        self.rope.len_chars()
    }

    pub fn is_empty(&self) -> bool {
        self.rope.len_chars() == 0
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn lines(&self) -> usize {
        self.rope.len_lines()
    }

    /// A line without its ending.
    pub fn line(&self, at: usize) -> String {
        let mut text = self.rope.line(at.min(self.lines() - 1)).to_string();
        while text.ends_with(['\n', '\r']) {
            text.pop();
        }
        text
    }

    pub fn line_of(&self, pos: usize) -> usize {
        self.rope.char_to_line(pos.min(self.len()))
    }

    pub fn line_start(&self, line: usize) -> usize {
        self.rope.line_to_char(line.min(self.lines() - 1))
    }

    pub fn line_end(&self, line: usize) -> usize {
        self.line_start(line) + self.line(line).chars().count()
    }

    pub fn selection(&self) -> Selection {
        self.selection
    }

    /// Puts the cursor somewhere else; typing after this starts a new undo step.
    pub fn select(&mut self, anchor: usize, head: usize) {
        let end = self.len();
        self.selection = Selection {
            anchor: anchor.min(end),
            head: head.min(end),
        };
        self.goal = None;
        self.seal();
    }

    pub fn selected(&self) -> Option<String> {
        let range = self.selection.range();
        (!range.is_empty()).then(|| self.rope.slice(range).to_string())
    }

    fn seal(&mut self) {
        if let Some(last) = self.undo.last_mut() {
            last.kind = Kind::Other;
        }
    }

    /// Whether there is something to save.
    pub fn modified(&self) -> bool {
        self.state() != self.saved
    }

    /// Which state of the text this is; undoing gives back the old one.
    pub fn state(&self) -> u64 {
        self.undo.last().map_or(0, |g| g.state)
    }

    /// The text in `state` is now what is in the file.
    pub fn saved_as(&mut self, state: u64) {
        self.saved = state;
        self.seal();
    }

    pub fn take_changed(&mut self) -> Option<Changed> {
        self.changed.take()
    }

    /// Gives back what was taken, for another to see it too.
    pub fn keep_changed(&mut self, changed: Changed) {
        self.changed = Some(match self.changed {
            Some(old) => Changed {
                first: old.first.min(changed.first),
                tail: old.tail.min(changed.tail),
            },
            None => changed,
        });
    }

    fn mark(&mut self, first: usize, lines_after: usize) {
        let tail = self.lines().saturating_sub(lines_after);
        let new = Changed { first, tail };
        self.changed = Some(match self.changed {
            Some(old) => Changed {
                first: old.first.min(new.first),
                tail: old.tail.min(new.tail),
            },
            None => new,
        });
        self.version += 1;
    }

    /// The one place where the text changes.
    fn splice(&mut self, at: usize, remove: usize, add: &str) -> String {
        let removed = self.rope.slice(at..at + remove).to_string();
        let first = self.rope.char_to_line(at);
        self.rope.remove(at..at + remove);
        self.rope.insert(at, add);
        let end = at + add.chars().count();
        let after = self.rope.char_to_line(end) + 1;
        self.mark(first, after);
        removed
    }

    /// Makes several changes as one step. Each is `(at, chars to remove, text)`, counted in the
    /// text as the changes before it have left it.
    fn edit(&mut self, changes: Vec<(usize, usize, String)>, after: Selection, kind: Kind) {
        let before = self.selection;
        let mut steps = Vec::with_capacity(changes.len());
        for (at, remove, added) in changes {
            if remove == 0 && added.is_empty() {
                continue;
            }
            let removed = self.splice(at, remove, &added);
            steps.push(Step { at, removed, added });
        }
        self.selection = after;
        self.goal = None;
        if steps.is_empty() {
            return;
        }
        self.redo.clear();
        self.states += 1;
        let joins = kind != Kind::Other
            && steps.len() == 1
            && self.undo.last().is_some_and(|last| {
                last.kind == kind && last.after == before && last.state != self.saved
            });
        match self.undo.last_mut() {
            Some(last) if joins => {
                last.steps.extend(steps);
                last.after = after;
                last.state = self.states;
            }
            _ => self.undo.push(Group {
                steps,
                before,
                after,
                kind,
                state: self.states,
            }),
        }
    }

    pub fn undo(&mut self) -> bool {
        let Some(group) = self.undo.pop() else {
            return false;
        };
        for step in group.steps.iter().rev() {
            self.splice(step.at, step.added.chars().count(), &step.removed);
        }
        self.selection = group.before;
        self.goal = None;
        self.redo.push(group);
        self.seal();
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(mut group) = self.redo.pop() else {
            return false;
        };
        for step in &group.steps {
            self.splice(step.at, step.removed.chars().count(), &step.added);
        }
        self.selection = group.after;
        self.goal = None;
        group.kind = Kind::Other;
        self.undo.push(group);
        true
    }

    /// Puts `text` where the selection is.
    pub fn insert(&mut self, text: &str, kind: Kind) {
        let range = self.selection.range();
        let at = range.start + text.chars().count();
        // A space or a new line ends the word that undo takes back.
        if kind == Kind::Typing && text.chars().all(char::is_whitespace) {
            self.seal();
        }
        self.edit(
            vec![(range.start, range.len(), text.to_string())],
            Selection::at(at),
            kind,
        );
    }

    fn erase(&mut self, range: Range<usize>) {
        self.edit(
            vec![(range.start, range.len(), String::new())],
            Selection::at(range.start),
            Kind::Erasing,
        );
    }

    /// The Backspace key: a letter, a word, or a level of indentation.
    pub fn backspace(&mut self, word: bool) {
        if !self.selection.is_empty() {
            let range = self.selection.range();
            return self.erase(range);
        }
        let head = self.selection.head;
        let from = if word {
            self.word_left(head)
        } else {
            let start = self.line_start(self.line_of(head));
            let before = self.rope.slice(start..head);
            if before.len_chars() > 0 && before.chars().all(|c| c == ' ') {
                head - ((before.len_chars() - 1) % TAB + 1)
            } else {
                self.step(head, false)
            }
        };
        let end = if head > 0 {
            self.cluster(head - 1).end
        } else {
            head
        };
        self.erase(from..end);
    }

    /// The Delete key.
    pub fn delete(&mut self, word: bool) {
        if !self.selection.is_empty() {
            let range = self.selection.range();
            return self.erase(range);
        }
        let head = self.selection.head;
        let to = if word {
            self.word_right(head)
        } else {
            self.step(head, true)
        };
        let start = if head < self.len() {
            self.cluster(head).start
        } else {
            head
        };
        self.erase(start..to);
    }

    /// A new line that starts indented like the one it leaves.
    pub fn newline(&mut self) {
        let at = self.selection.range().start;
        let line = self.line_of(at);
        let before = at - self.line_start(line);
        let indent: String = self
            .line(line)
            .chars()
            .take(before)
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();
        self.insert(&format!("\n{indent}"), Kind::Other);
    }

    /// The lines the selection touches.
    fn selected_lines(&self) -> Range<usize> {
        let range = self.selection.range();
        let first = self.line_of(range.start);
        let mut last = self.line_of(range.end);
        // A selection that ends at the start of a line does not take that line.
        if last > first && range.end == self.line_start(last) {
            last -= 1;
        }
        first..last + 1
    }

    /// The Tab key: indents the selected lines, or fills to the next tab stop.
    pub fn tab(&mut self, tabs: bool) {
        let lines = self.selected_lines();
        if !self.selection.is_empty() && lines.len() > 1 {
            return self.indent(tabs);
        }
        if tabs {
            return self.insert("\t", Kind::Other);
        }
        let at = self.selection.range().start;
        let line = self.line_of(at);
        let column = crate::layout::column(&self.line(line), at - self.line_start(line));
        self.insert(&" ".repeat(TAB - column % TAB), Kind::Other);
    }

    pub fn indent(&mut self, tabs: bool) {
        let unit = if tabs {
            "\t".to_string()
        } else {
            " ".repeat(TAB)
        };
        let mut changes = Vec::new();
        let mut selection = self.selection;
        let mut shift = 0;
        for line in self.selected_lines() {
            if self.line(line).is_empty() {
                continue;
            }
            let at = self.line_start(line) + shift;
            changes.push((at, 0, unit.clone()));
            shift += unit.len();
            for end in [&mut selection.anchor, &mut selection.head] {
                if *end >= at {
                    *end += unit.len();
                }
            }
        }
        self.edit(changes, selection, Kind::Other);
    }

    pub fn outdent(&mut self) {
        let mut changes = Vec::new();
        let mut selection = self.selection;
        let mut shift = 0;
        for line in self.selected_lines() {
            let text = self.line(line);
            let count = if text.starts_with('\t') {
                1
            } else {
                text.chars().take(TAB).take_while(|c| *c == ' ').count()
            };
            if count == 0 {
                continue;
            }
            let at = self.line_start(line) - shift;
            changes.push((at, count, String::new()));
            shift += count;
            for end in [&mut selection.anchor, &mut selection.head] {
                if *end > at {
                    *end -= count.min(*end - at);
                }
            }
        }
        self.edit(changes, selection, Kind::Other);
    }

    // ----- moving ---------------------------------------------------------------------------

    fn char(&self, at: usize) -> char {
        self.rope.char(at)
    }

    // Rope offsets are scalar values, GraphemeCursor uses bytes. Usually
    // everything we need is in a single rope chunk. At a chunk seam give
    // the cursor the whole logical line (including its line ending).
    fn step(&self, pos: usize, right: bool) -> usize {
        if (right && pos == self.len()) || (!right && pos == 0) {
            return pos;
        }
        let inside = if right { pos } else { pos - 1 };
        let byte = self.rope.char_to_byte(pos);
        let (chunk, base, _, _) = self.rope.chunk_at_char(inside);
        let advance = |cursor: &mut GraphemeCursor, text: &str, start| {
            if right {
                cursor.next_boundary(text, start)
            } else {
                cursor.prev_boundary(text, start)
            }
        };
        let mut cursor = GraphemeCursor::new(byte, self.rope.len_bytes(), true);
        if let Ok(Some(to)) = advance(&mut cursor, chunk, base) {
            return self.rope.byte_to_char(to);
        }
        let line = self.line_of(inside);
        let start = self.line_start(line);
        let slice = self.rope.line(line);
        let text = slice.to_string();
        let mut cursor = GraphemeCursor::new(slice.char_to_byte(pos - start), text.len(), true);
        let to = advance(&mut cursor, &text, 0)
            .ok()
            .flatten()
            .unwrap_or(if right { text.len() } else { 0 });
        start + slice.byte_to_char(to)
    }

    fn cluster(&self, at: usize) -> Range<usize> {
        let end = self.step(at, true);
        self.step(end, false)..end
    }

    pub fn word_left(&self, mut pos: usize) -> usize {
        let mut run = Class::Space;
        while pos > 0 {
            let prev = self.step(pos, false);
            let kind = class(self.char(prev));
            if run != Class::Space && kind != run {
                break;
            }
            run = kind;
            pos = prev;
        }
        pos
    }

    pub fn word_right(&self, mut pos: usize) -> usize {
        let mut run = Class::Space;
        while pos < self.len() {
            let kind = class(self.char(pos));
            if run != Class::Space && kind != run {
                break;
            }
            run = kind;
            pos = self.step(pos, true);
        }
        pos
    }

    /// Where `movement` takes the cursor from where it is.
    pub fn target(&self, movement: Move) -> usize {
        let head = self.selection.head;
        match movement {
            Move::Left => self.step(head, false),
            Move::Right => self.step(head, true),
            Move::WordLeft => self.word_left(head),
            Move::WordRight => self.word_right(head),
            Move::LineStart => {
                let line = self.line_of(head);
                let start = self.line_start(line);
                let first = start
                    + self
                        .line(line)
                        .chars()
                        .take_while(|c| c.is_whitespace())
                        .count();
                if head == first {
                    start
                } else {
                    first
                }
            }
            Move::LineEnd => self.line_end(self.line_of(head)),
            Move::Start => 0,
            Move::End => self.len(),
        }
    }

    pub fn go(&mut self, movement: Move, extend: bool) {
        // With a selection, Left and Right go to its ends.
        let range = self.selection.range();
        let to = match movement {
            Move::Left if !extend && !range.is_empty() => range.start,
            Move::Right if !extend && !range.is_empty() => range.end,
            _ => self.target(movement),
        };
        let anchor = if extend { self.selection.anchor } else { to };
        self.select(anchor, to);
    }

    pub fn select_all(&mut self) {
        self.select(0, self.len());
    }

    /// The word, run of spaces or run of signs at `pos`.
    pub fn word_at(&self, pos: usize) -> Range<usize> {
        let line = self.line_of(pos);
        let (start, end) = (self.line_start(line), self.line_end(line));
        if start == end {
            return start..start;
        }
        let cluster = self.cluster(pos.clamp(start, end - 1));
        let (mut from, mut to) = (cluster.start, cluster.end);
        let kind = class(self.char(from));
        while from > start {
            let prev = self.step(from, false);
            if class(self.char(prev)) != kind {
                break;
            }
            from = prev;
        }
        while to < end && class(self.char(to)) == kind {
            to = self.step(to, true);
        }
        from..to
    }

    /// The whole line at `pos`, with its ending.
    pub fn line_range(&self, pos: usize) -> Range<usize> {
        let line = self.line_of(pos);
        let end = if line + 1 < self.lines() {
            self.line_start(line + 1)
        } else {
            self.len()
        };
        self.line_start(line)..end
    }

    // ----- finding --------------------------------------------------------------------------

    /// Every place `query` is found, none overlapping.
    pub fn find(&self, query: &str, match_case: bool) -> Vec<Range<usize>> {
        let fold = |c: char| {
            if match_case {
                c
            } else {
                c.to_lowercase().next().unwrap_or(c)
            }
        };
        let needle: Vec<char> = query.chars().map(fold).collect();
        if needle.is_empty() {
            return Vec::new();
        }
        // Knuth-Morris-Pratt over the rope. A prefix table replaces a copy of the
        // full document. Offsets stay in original scalar values, even across chunks.
        let mut prefix = vec![0; needle.len()];
        let mut matched = 0;
        for i in 1..needle.len() {
            while matched > 0 && needle[matched] != needle[i] {
                matched = prefix[matched - 1];
            }
            if needle[matched] == needle[i] {
                matched += 1;
            }
            prefix[i] = matched;
        }
        let boundary =
            |at| at == 0 || at == self.len() || self.step(self.step(at, false), true) == at;
        let mut found = Vec::new();
        matched = 0;
        for (i, c) in self.rope.chars().map(fold).enumerate() {
            while matched > 0 && needle[matched] != c {
                matched = prefix[matched - 1];
            }
            if needle[matched] == c {
                matched += 1;
            }
            if matched == needle.len() {
                let end = i + 1;
                let start = end - matched;
                // A failed boundary check may still have an overlapping successor.
                if boundary(start) && boundary(end) {
                    found.push(start..end);
                    matched = 0;
                } else {
                    matched = prefix[matched - 1];
                }
            }
        }
        found
    }

    /// Replaces what is at `range` with `with`.
    pub fn replace(&mut self, range: Range<usize>, with: &str) {
        let after = Selection::at(range.start + with.chars().count());
        self.edit(
            vec![(range.start, range.len(), with.to_string())],
            after,
            Kind::Other,
        );
    }

    /// Replaces every match, as one step. Returns how many there were.
    pub fn replace_all(&mut self, query: &str, match_case: bool, with: &str) -> usize {
        let found = self.find(query, match_case);
        let added = with.chars().count();
        let mut changes = Vec::with_capacity(found.len());
        // From the end, so that earlier places stay where they are.
        for range in found.iter().rev() {
            changes.push((range.start, range.len(), with.to_string()));
        }
        let head = found
            .first()
            .map_or(self.selection.head, |r| r.start + added);
        let count = found.len();
        self.edit(changes, Selection::at(head), Kind::Other);
        count
    }

    /// The bracket beside the cursor and the one that matches it.
    pub fn matching_bracket(&self) -> Option<(usize, usize)> {
        const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];
        // Far enough for any screen; a search of the whole file would be felt while typing.
        const REACH: usize = 100_000;
        let head = self.selection.head;
        let beside = [head.checked_sub(1), (head < self.len()).then_some(head)];
        beside.into_iter().flatten().find_map(|at| {
            let c = self.char(at);
            let (open, close, forward) = PAIRS.iter().find_map(|&(open, close)| {
                if c == open {
                    Some((open, close, true))
                } else if c == close {
                    Some((open, close, false))
                } else {
                    None
                }
            })?;
            let mut depth = 0_usize;
            let mut chars = self.rope.chars_at(if forward { at } else { at + 1 });
            for step in 0..REACH {
                let next = if forward { chars.next() } else { chars.prev() }?;
                if next == if forward { open } else { close } {
                    depth += 1;
                } else if next == if forward { close } else { open } {
                    depth -= 1;
                    if depth == 0 {
                        let other = if forward { at + step } else { at - step };
                        return Some((at, other));
                    }
                }
            }
            None
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_and_erasure_keep_graphemes_whole() {
        for unit in [
            "a\u{301}",
            "か\u{3099}",
            "ש\u{5b8}",
            "👩‍💻",
            "🇪🇸",
            "👍🏽",
            "\r\n",
            "한",
        ] {
            let text = format!("x{unit}y");
            let mut b = Buffer::new(&text);
            b.select(1, 1);
            b.go(Move::Right, false);
            assert_eq!(b.selection().head, 1 + unit.chars().count());
            assert_eq!(b.target(Move::Left), 1);
            b.backspace(false);
            assert_eq!(b.text(), "xy");
            b.undo();
            assert_eq!(b.text(), text);
            b.redo();
            assert_eq!(b.text(), "xy");
            b.undo();
            b.select(2, 2);
            b.delete(false);
            assert_eq!(b.text(), "xy");
        }
    }

    #[test]
    fn words_and_long_rope_seams() {
        let b = Buffer::new("an\u{303}o de");
        assert_eq!(b.word_at(2), 0..4);
        assert_eq!(b.word_right(0), 4);
        assert_eq!(b.word_left(5), 0);
        let mut b = Buffer::new(&format!("x{}y", "\u{301}".repeat(1500)));
        assert_eq!(b.target(Move::Right), 1501);
        b.select(1501, 1501);
        b.backspace(false);
        assert_eq!(b.text(), "y");
    }

    fn typed(buffer: &mut Buffer, text: &str) {
        for c in text.chars() {
            buffer.insert(&c.to_string(), Kind::Typing);
        }
    }

    #[test]
    fn undo_takes_back_a_word_at_a_time_and_knows_the_saved_text() {
        let mut buffer = Buffer::new("");
        typed(&mut buffer, "one two");
        assert!(buffer.modified());
        assert!(buffer.undo());
        assert_eq!(buffer.text(), "one");
        assert!(buffer.undo());
        assert_eq!(buffer.text(), "");
        assert!(!buffer.modified(), "back to how it was opened");
        assert!(buffer.redo() && buffer.redo());
        assert_eq!(buffer.text(), "one two");
        buffer.saved_as(buffer.state());
        assert!(!buffer.modified());
        typed(&mut buffer, "s");
        assert!(buffer.modified());
        buffer.undo();
        assert_eq!(buffer.text(), "one two");
        assert!(!buffer.modified());
    }

    #[test]
    fn a_new_line_keeps_the_indentation_and_backspace_takes_a_level() {
        let mut buffer = Buffer::new("    if x:");
        buffer.select(9, 9);
        buffer.newline();
        assert_eq!(buffer.text(), "    if x:\n    ");
        buffer.tab(false);
        assert_eq!(buffer.line(1), "        ");
        buffer.backspace(false);
        assert_eq!(buffer.line(1), "    ");
        buffer.backspace(false);
        buffer.backspace(false);
        assert_eq!(buffer.text(), "    if x:");
    }

    #[test]
    fn several_lines_are_indented_and_back() {
        let mut buffer = Buffer::new("a\n\nbb\nc");
        buffer.select(0, 5);
        buffer.tab(false);
        assert_eq!(buffer.text(), "    a\n\n    bb\nc");
        assert_eq!(buffer.selected().as_deref(), Some("a\n\n    bb"));
        buffer.outdent();
        assert_eq!(buffer.text(), "a\n\nbb\nc");
        buffer.undo();
        assert_eq!(buffer.text(), "    a\n\n    bb\nc");
    }

    #[test]
    fn words_and_line_ends_are_found() {
        let mut buffer = Buffer::new("  let total = a+b;\nx");
        buffer.go(Move::WordRight, false);
        assert_eq!(buffer.selection().head, 5);
        buffer.go(Move::LineEnd, false);
        assert_eq!(buffer.selection().head, 18);
        buffer.go(Move::LineStart, false);
        assert_eq!(buffer.selection().head, 2);
        buffer.go(Move::LineStart, false);
        assert_eq!(buffer.selection().head, 0);
        assert_eq!(buffer.word_at(7), 6..11);
        assert_eq!(buffer.line_range(3), 0..19);
        buffer.select(18, 18);
        buffer.backspace(true);
        assert_eq!(buffer.line(0), "  let total = a+b");
    }

    #[test]
    fn replacing_never_tears_apart_a_grapheme() {
        let input = "a\u{301} a 🇪🇸👍🏽👩‍💻か\u{3099}👩";
        let mut b = Buffer::new(input);
        for part in ["\u{301}", "🇪", "👍", "🏽", "💻", "か"] {
            assert!(b.find(part, true).is_empty());
        }
        assert_eq!(b.replace_all("👩", true, "X"), 1);
        assert!(b.text().ends_with("👩‍💻か\u{3099}X"));
        b.undo();
        assert_eq!(b.text(), input);
        assert_eq!(b.replace_all("a", true, "z"), 1);
        assert_eq!(b.replace_all("👍🏽", true, "🫪"), 1);
        assert_eq!(b.text(), "a\u{301} z 🇪🇸🫪👩‍💻か\u{3099}👩");
    }

    #[test]
    fn search_handles_repeated_prefixes_and_chunk_boundaries() {
        let mut b = Buffer::new(&format!("{}B😀😀", "a".repeat(9000)));
        assert_eq!(b.find("aaaab", false), vec![8996..9001]);
        assert_eq!(b.find("aaa", true).len(), 3000);
        assert!(b.find("", false).is_empty());
        assert_eq!(b.replace_all("😀", true, "!"), 2);
        b.undo();
        assert!(b.text().ends_with("B😀😀"));
        assert_eq!(Buffer::new("aaaaa").find("aa", true), vec![0..2, 2..4]);
    }

    #[test]
    fn finding_and_replacing() {
        let mut buffer = Buffer::new("Año año\nAÑO");
        assert_eq!(buffer.find("año", false), [0..3, 4..7, 8..11]);
        assert_eq!(buffer.find("año", true).first(), Some(&(4..7)));
        assert!(buffer.find("", false).is_empty());
        assert_eq!(buffer.replace_all("año", false, "year"), 3);
        assert_eq!(buffer.text(), "year year\nyear");
        buffer.undo();
        assert_eq!(buffer.text(), "Año año\nAÑO");
    }

    #[test]
    fn brackets_are_matched_both_ways() {
        let mut buffer = Buffer::new("f(a[1], {b: (2)})");
        buffer.select(2, 2);
        assert_eq!(buffer.matching_bracket(), Some((1, 16)));
        buffer.select(17, 17);
        assert_eq!(buffer.matching_bracket(), Some((16, 1)));
        buffer.select(0, 0);
        assert_eq!(buffer.matching_bracket(), None);
    }

    #[test]
    fn what_changed_is_said_once_and_covers_every_edit() {
        let mut buffer = Buffer::new("a\nb\nc\nd\ne");
        buffer.select(2, 2);
        buffer.insert("x\ny", Kind::Other);
        assert_eq!(buffer.take_changed(), Some(Changed { first: 1, tail: 3 }));
        assert_eq!(buffer.take_changed(), None);
        buffer.select(0, 0);
        buffer.insert("0", Kind::Typing);
        buffer.select(buffer.len(), buffer.len());
        buffer.insert("9", Kind::Typing);
        assert_eq!(buffer.take_changed(), Some(Changed { first: 0, tail: 0 }));
    }
}
