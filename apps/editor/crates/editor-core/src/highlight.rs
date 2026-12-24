//! Colouring code, a line at a time and only as far as has been looked at. Grammars and themes
//! are Sublime Text's, as `bat` collects them.

use std::ops::Range;
use std::path::Path;
use std::sync::LazyLock;

use ropey::Rope;
use syntect::highlighting::{HighlightIterator, HighlightState, Highlighter, Theme};
use syntect::parsing::{ParseState, ScopeStack, SyntaxReference, SyntaxSet};
use two_face::theme::{EmbeddedLazyThemeSet, EmbeddedThemeName};

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);
static THEMES: LazyLock<EmbeddedLazyThemeSet> = LazyLock::new(two_face::theme::extra);

/// A state is kept every this many lines, to go on from after a change.
const EVERY: usize = 64;
/// Lines longer than this are left as they are: minified files would freeze the window.
const LONG: usize = 4000;

/// A run of one colour, in bytes of the line.
pub type Span = (Range<usize>, [u8; 3]);

fn theme(dark: bool) -> &'static Theme {
    THEMES.get(if dark {
        EmbeddedThemeName::OneHalfDark
    } else {
        EmbeddedThemeName::OneHalfLight
    })
}

fn by_name(name: &str) -> Option<&'static SyntaxReference> {
    SYNTAXES
        .find_syntax_by_name(name)
        .filter(|s| s.name != "Plain Text")
}

/// The languages that can be chosen, by name.
pub fn languages() -> Vec<&'static str> {
    let mut names: Vec<&str> = SYNTAXES
        .syntaxes()
        .iter()
        .filter(|s| !s.hidden && s.name != "Plain Text")
        .map(|s| s.name.as_str())
        .collect();
    names.sort_unstable_by_key(|n| n.to_lowercase());
    names
}

/// The language of a file, from its name or how it starts.
pub fn language_of(path: &Path, first_line: &str) -> Option<&'static str> {
    let name = path.file_name()?.to_string_lossy();
    let found = SYNTAXES
        .find_syntax_by_extension(&name)
        .or_else(|| {
            let extension = path.extension()?.to_string_lossy();
            SYNTAXES.find_syntax_by_extension(&extension)
        })
        .or_else(|| SYNTAXES.find_syntax_by_first_line(first_line));
    found
        .filter(|s| s.name != "Plain Text")
        .map(|s| s.name.as_str())
}

#[derive(Clone)]
struct State {
    parse: ParseState,
    highlight: HighlightState,
}

pub struct Colouring {
    dark: bool,
    /// The colours of each line parsed so far.
    lines: Vec<Vec<Span>>,
    /// The state before line `EVERY * index`.
    kept: Vec<State>,
    /// The state before line `lines.len()`.
    next: State,
}

fn begin(syntax: &SyntaxReference, dark: bool) -> State {
    let highlighter = Highlighter::new(theme(dark));
    State {
        parse: ParseState::new(syntax),
        highlight: HighlightState::new(&highlighter, ScopeStack::new()),
    }
}

impl Colouring {
    /// `None` when there is no such language.
    pub fn new(language: &str, dark: bool) -> Option<Self> {
        let syntax = by_name(language)?;
        let next = begin(syntax, dark);
        Some(Self {
            dark,
            lines: Vec::new(),
            kept: vec![next.clone()],
            next,
        })
    }

    pub fn dark(&self) -> bool {
        self.dark
    }

    /// Forgets what was worked out from `line` on, because it changed.
    pub fn changed(&mut self, line: usize) {
        if line >= self.lines.len() {
            return;
        }
        let index = (line / EVERY).min(self.kept.len() - 1);
        self.next = self.kept[index].clone();
        self.kept.truncate(index + 1);
        self.lines.truncate(index * EVERY);
    }

    fn step(&mut self, text: &str) {
        let at = self.lines.len();
        if at % EVERY == 0 && at / EVERY == self.kept.len() {
            self.kept.push(self.next.clone());
        }
        let mut spans = Vec::new();
        if text.len() <= LONG {
            if let Ok(changes) = self.next.parse.parse_line(text, &SYNTAXES) {
                let highlighter = Highlighter::new(theme(self.dark));
                let mut start = 0;
                for (style, piece) in
                    HighlightIterator::new(&mut self.next.highlight, &changes, text, &highlighter)
                {
                    let end = start + piece.len();
                    let c = style.foreground;
                    spans.push((start..end, [c.r, c.g, c.b]));
                    start = end;
                }
            }
        }
        self.lines.push(spans);
    }

    /// The colours of `line`, working out at most `budget` lines to get there. `None` when it is
    /// not there yet: ask again.
    pub fn line(&mut self, rope: &Rope, line: usize, budget: &mut usize) -> Option<&[Span]> {
        while self.lines.len() <= line && self.lines.len() < rope.len_lines() {
            if *budget == 0 {
                return None;
            }
            *budget -= 1;
            let text = rope.line(self.lines.len()).to_string();
            self.step(&text);
        }
        self.lines.get(line).map(Vec::as_slice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_language_follows_the_name_or_the_first_line() {
        let of = |name: &str, first: &str| language_of(Path::new(name), first);
        assert_eq!(of("/a/main.rs", ""), Some("Rust"));
        assert_eq!(of("/a/Makefile", ""), Some("Makefile"));
        assert_eq!(of("/a/Cargo.toml", ""), Some("TOML"));
        assert!(of("/a/run", "#!/bin/bash\n").is_some());
        assert_eq!(of("/a/notes.txt", "hello"), None);
        assert!(languages().contains(&"Python"));
    }

    #[test]
    fn colours_are_worked_out_again_after_a_change() {
        let mut text = "let x = 1;\n".repeat(200);
        let rope = Rope::from_str(&text);
        let mut colouring = Colouring::new("Rust", false).unwrap();
        let mut budget = 100;
        assert!(colouring.line(&rope, 150, &mut budget).is_none());
        budget = 100;
        let before = colouring.line(&rope, 150, &mut budget).unwrap().to_vec();
        assert!(before.len() > 1, "a keyword and a number differ");

        // A comment opened above turns everything after it into a comment.
        text.replace_range(0..3, "/* ");
        let rope = Rope::from_str(&text);
        colouring.changed(0);
        let mut budget = 1000;
        let after = colouring.line(&rope, 150, &mut budget).unwrap();
        assert_ne!(after, before.as_slice());
        assert_eq!(after.len(), 1);
    }

    /// The grammars compiled in carry licences that ask to be shipped with them: the package
    /// installs `apps/editor/licenses/syntax-definitions.md`, which must be the list of this
    /// version of `two-face`.
    #[test]
    fn the_grammar_licences_are_the_ones_shipped() {
        let current = two_face::acknowledgement::listing().to_md();
        let trimmed = |text: &str| -> Vec<String> {
            text.trim_end()
                .lines()
                .map(|l| l.trim_end().into())
                .collect()
        };
        let shipped = include_str!("../../../licenses/syntax-definitions.md");
        assert_eq!(trimmed(shipped), trimmed(&current));
    }
}
