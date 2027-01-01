//! What `/` offers at the start of a line, as Notion does: the kinds of block a note can hold.
//! Positions count characters, as a cursor does.

use crate::{markdown, table};

/// A kind of block that can be put where `/` was typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Block {
    Title,
    Heading,
    Subheading,
    Bullets,
    Numbered,
    Checklist,
    Quote,
    Code,
    Table,
    Picture,
    Drawing,
    Link,
}

/// Every block, in the order they are offered, with its name in English.
pub const BLOCKS: &[(Block, &str)] = &[
    (Block::Title, "Title"),
    (Block::Heading, "Heading"),
    (Block::Subheading, "Subheading"),
    (Block::Bullets, "Bulleted list"),
    (Block::Numbered, "Numbered list"),
    (Block::Checklist, "Checklist"),
    (Block::Quote, "Quote"),
    (Block::Code, "Code block"),
    (Block::Table, "Table"),
    (Block::Picture, "Picture"),
    (Block::Drawing, "Drawing"),
    (Block::Link, "Link to a note"),
];

/// The longest word after `/` that still asks for a block.
const LONGEST: usize = 20;

/// The word being typed after a `/` that opens a line, with the character where the `/` is. A
/// `/` in the middle of a sentence or inside a code block is only a `/`.
pub fn typing(text: &str, cursor: usize) -> Option<(usize, String)> {
    let before: Vec<char> = text.chars().take(cursor).collect();
    let line = before.iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1);
    let indent = before[line..]
        .iter()
        .take_while(|c| matches!(c, ' ' | '\t'))
        .count();
    let start = line + indent;
    let (first, word) = before.get(start..)?.split_first()?;
    if *first != '/' || word.len() > LONGEST || !word.iter().all(|c| c.is_alphanumeric()) {
        return None;
    }
    let number = before[..line].iter().filter(|c| **c == '\n').count();
    let code = markdown::fenced(&before.iter().collect::<String>());
    (!code.contains(&number)).then(|| (start, word.iter().collect()))
}

/// What is left to do once a block was chosen.
#[derive(Debug, PartialEq, Eq)]
pub struct Applied {
    pub text: String,
    /// The characters to select: both the same is where the cursor goes.
    pub select: (usize, usize),
}

/// Puts `block` where `/word` was typed, from the `/` at `start` to `cursor`. A table is made
/// with `headings`, and its first one is left selected, to be typed over. A picture and a drawing
/// come from the app: here the `/word` only goes. A title or a quote also loses the indentation.
pub fn apply(text: &str, start: usize, cursor: usize, block: Block, headings: &[&str]) -> Applied {
    let byte = |at: usize| text.char_indices().nth(at).map_or(text.len(), |(b, _)| b);
    let (mut from, to) = (byte(start), byte(cursor));
    // The signs of a title and of a quote only count at the very start of a line.
    let mut start = start;
    if matches!(
        block,
        Block::Title | Block::Heading | Block::Subheading | Block::Quote
    ) {
        let indent = text[..from].len() - text[..from].trim_end_matches([' ', '\t']).len();
        from -= indent;
        start -= indent;
    }
    // What was on the line after the cursor stays on it.
    let (before, after, inside): (String, String, usize) = match block {
        Block::Title => ("# ".into(), String::new(), 2),
        Block::Heading => ("## ".into(), String::new(), 3),
        Block::Subheading => ("### ".into(), String::new(), 4),
        Block::Bullets => ("- ".into(), String::new(), 2),
        Block::Numbered => ("1. ".into(), String::new(), 3),
        Block::Checklist => ("- [ ] ".into(), String::new(), 6),
        Block::Quote => ("> ".into(), String::new(), 2),
        Block::Code => ("```\n".into(), "\n```".into(), 4),
        Block::Table => (table::new(headings), String::new(), 0),
        Block::Picture | Block::Drawing => (String::new(), String::new(), 0),
        Block::Link => ("[[".into(), String::new(), 2),
    };
    let mut rest = text[to..].to_string();
    // A code block takes what was left of the line in, not after its closing fence.
    let kept = if block == Block::Code {
        let end = rest.find('\n').unwrap_or(rest.len());
        rest.drain(..end).collect()
    } else {
        String::new()
    };
    if block == Block::Table && !rest.is_empty() && !rest.starts_with('\n') {
        rest.insert(0, '\n');
    }
    let new = format!("{}{before}{kept}{after}{rest}", &text[..from]);
    let select = match (block, headings.first()) {
        // Past the `| ` of the first heading.
        (Block::Table, Some(first)) => (start + 2, start + 2 + first.chars().count()),
        _ => (start + inside, start + inside),
    };
    Applied { text: new, select }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slash_that_opens_a_line_asks_for_a_block() {
        assert_eq!(typing("/", 1), Some((0, String::new())));
        assert_eq!(typing("a\n  /tit", 8), Some((4, "tit".into())));
        assert_eq!(typing("Ñu\n/lista", 9), Some((3, "lista".into())));
    }

    #[test]
    fn a_slash_elsewhere_is_only_a_slash() {
        assert_eq!(typing("and/or", 6), None);
        assert_eq!(typing("see /etc", 8), None);
        assert_eq!(typing("/etc/fstab", 10), None);
        assert_eq!(typing("/a b", 4), None);
        assert_eq!(typing("```\n/x", 6), None);
        assert_eq!(typing("```\n```\n/x", 10), Some((8, "x".into())));
        assert_eq!(typing("", 0), None);
    }

    #[test]
    fn a_line_block_takes_the_place_of_what_was_typed() {
        let done = apply("a\n/che\nb", 2, 6, Block::Checklist, &[]);
        assert_eq!(done.text, "a\n- [ ] \nb");
        assert_eq!(done.select, (8, 8));
        let done = apply("/t", 0, 2, Block::Title, &[]);
        assert_eq!((done.text.as_str(), done.select), ("# ", (2, 2)));
    }

    #[test]
    fn a_slash_after_a_shorter_fence_is_still_in_the_code() {
        assert_eq!(typing("````\n```\n/x", 11), None);
    }

    #[test]
    fn an_indented_title_or_quote_loses_the_indentation() {
        // Their signs only count at the very start of a line.
        for (block, sign) in [
            (Block::Title, "# "),
            (Block::Heading, "## "),
            (Block::Subheading, "### "),
            (Block::Quote, "> "),
        ] {
            let done = apply("a\n  /t", 4, 6, block, &[]);
            assert_eq!(done.text, format!("a\n{sign}"));
            let end = 2 + sign.len();
            assert_eq!(done.select, (end, end));
        }
        // A list keeps it: that is how it nests.
        let done = apply("  /b", 2, 4, Block::Bullets, &[]);
        assert_eq!((done.text.as_str(), done.select), ("  - ", (4, 4)));
    }

    #[test]
    fn a_code_block_leaves_the_cursor_inside() {
        let done = apply("/code", 0, 5, Block::Code, &[]);
        assert_eq!(done.text, "```\n\n```");
        assert_eq!(done.select, (4, 4));
    }

    #[test]
    fn a_table_is_left_with_its_first_heading_selected() {
        let done = apply("/tab\nfin", 0, 4, Block::Table, &["Uno", "Dos"]);
        assert!(done.text.starts_with("| Uno"), "{}", done.text);
        assert!(done.text.ends_with("\nfin"), "{}", done.text);
        let selected: String = done
            .text
            .chars()
            .skip(done.select.0)
            .take(done.select.1 - done.select.0)
            .collect();
        assert_eq!(selected, "Uno");
    }

    #[test]
    fn a_picture_only_takes_the_word_away() {
        let done = apply("x\n/pic", 2, 6, Block::Picture, &[]);
        assert_eq!((done.text.as_str(), done.select), ("x\n", (2, 2)));
    }

    #[test]
    fn a_code_block_keeps_the_rest_of_the_line_inside() {
        let done = apply("/codehello\nafter", 0, 5, Block::Code, &[]);
        assert_eq!(done.text, "```\nhello\n```\nafter");
        assert_eq!(done.select, (4, 4));
    }
}
