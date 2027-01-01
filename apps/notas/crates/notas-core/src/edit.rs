//! What the keys and clicks of the editor do to a note's text. Positions count characters, as a
//! cursor does.

use crate::markdown::{self, Enter};

/// The byte where character `at` starts, or the end of the text.
fn byte(text: &str, at: usize) -> usize {
    text.char_indices().nth(at).map_or(text.len(), |(b, _)| b)
}

/// The line that holds character `at`: its first character, and its text.
fn line_at(text: &str, at: usize) -> (usize, &str) {
    let cut = byte(text, at);
    let start = text[..cut].rfind('\n').map_or(0, |b| b + 1);
    let end = text[cut..].find('\n').map_or(text.len(), |b| cut + b);
    (text[..start].chars().count(), &text[start..end])
}

/// Which line character `at` is on, counted from 0.
pub fn line_of(text: &str, at: usize) -> usize {
    text.chars().take(at).filter(|c| *c == '\n').count()
}

/// The character where the box of line `line` starts, if the line has one. `column` must be on
/// the box.
pub fn box_at(text: &str, line: usize, column: usize) -> bool {
    if markdown::fenced(text).contains(&line) {
        return false;
    }
    text.split('\n')
        .nth(line)
        .and_then(markdown::checkbox)
        .is_some_and(|(at, _)| (at..at + 3).contains(&column))
}

/// Ticks or unticks the box on `line`.
pub fn toggle_box(text: &str, line: usize) -> Option<String> {
    if markdown::fenced(text).contains(&line) {
        return None;
    }
    let start: usize = text.split_inclusive('\n').take(line).map(str::len).sum();
    let found = text.get(start..)?.split('\n').next()?;
    let (at, done) = markdown::checkbox(found)?;
    let mark = start + byte(found, at + 1);
    let mut out = text.to_string();
    out.replace_range(mark..=mark, if done { " " } else { "x" });
    Some(out)
}

/// Turns the line of the cursor into a checklist item, or back. Returns the text and where the
/// cursor goes.
pub fn checklist(text: &str, cursor: usize) -> (String, usize) {
    let (start, line) = line_at(text, cursor);
    let (from, to, with) = if let Some((at, _)) = markdown::checkbox(line) {
        (at - 2, line.chars().count().min(at + 4), "")
    } else if line.starts_with("- ") {
        (2, 2, "[ ] ")
    } else {
        (0, 0, "- [ ] ")
    };
    let (from, to) = (start + from, start + to);
    let mut out = text.to_string();
    out.replace_range(byte(text, from)..byte(text, to), with);
    let added = with.chars().count();
    let cursor = if cursor >= to {
        cursor - (to - from) + added
    } else {
        cursor.min(from + added)
    };
    (out, cursor)
}

/// Puts `sign` around the characters from `a` to `b`, or places the cursor between two of them
/// when there is nothing selected. Returns the text and the new selection.
pub fn wrap(text: &str, a: usize, b: usize, sign: &str) -> (String, usize, usize) {
    let (a, b) = (a.min(b), a.max(b));
    let n = sign.chars().count();
    let mut out = text.to_string();
    out.insert_str(byte(text, b), sign);
    out.insert_str(byte(text, a), sign);
    (out, a + n, b + n)
}

/// What Enter does with the cursor at the end of a list item: the next item starts, or an empty
/// one ends the list. `None` when Enter is just Enter.
pub fn enter(text: &str, cursor: usize) -> Option<(String, usize)> {
    let at_end = text.chars().nth(cursor).is_none_or(|c| c == '\n');
    if !at_end || markdown::fenced(text).contains(&line_of(text, cursor)) {
        return None;
    }
    let (start, line) = line_at(text, cursor);
    let mut out = text.to_string();
    match markdown::enter(line)? {
        Enter::Continue(sign) => {
            let next = format!("\n{sign}");
            out.insert_str(byte(text, cursor), &next);
            Some((out, cursor + next.chars().count()))
        }
        Enter::End => {
            out.replace_range(byte(text, start)..byte(text, cursor), "");
            Some((out, start))
        }
    }
}

/// Puts `block` on a line of its own at the cursor. Returns the text and where the cursor goes:
/// the start of the line after it.
pub fn insert_block(text: &str, cursor: usize, block: &str) -> (String, usize) {
    let at = byte(text, cursor);
    let before = if at == 0 || text[..at].ends_with('\n') {
        ""
    } else {
        "\n"
    };
    let after = if text[at..].starts_with('\n') {
        ""
    } else {
        "\n"
    };
    let mut out = text.to_string();
    out.insert_str(at, &format!("{before}{block}{after}"));
    let added = before.len() + block.chars().count() + 1;
    (out, cursor + added)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_is_ticked_and_unticked() {
        let text = "Ñandú\n- [ ] pan\n- [x] sal";
        assert_eq!(
            toggle_box(text, 1).as_deref(),
            Some("Ñandú\n- [x] pan\n- [x] sal")
        );
        assert_eq!(
            toggle_box(text, 2).as_deref(),
            Some("Ñandú\n- [ ] pan\n- [ ] sal")
        );
        assert_eq!(toggle_box(text, 0), None);
        assert_eq!(toggle_box(text, 9), None);
        assert!(box_at(text, 1, 2) && box_at(text, 1, 4) && !box_at(text, 1, 6));
        assert_eq!(line_of(text, 6), 1);
    }

    #[test]
    fn a_line_becomes_a_checklist_and_back() {
        let (on, cursor) = checklist("uno\ndós\ntres", 7);
        assert_eq!((on.as_str(), cursor), ("uno\n- [ ] dós\ntres", 13));
        let (off, cursor) = checklist(&on, cursor);
        assert_eq!((off.as_str(), cursor), ("uno\ndós\ntres", 7));
        assert_eq!(checklist("- item", 0).0, "- [ ] item");
        assert_eq!(checklist("", 0), ("- [ ] ".to_string(), 6));
    }

    #[test]
    fn signs_go_around_what_is_selected() {
        assert_eq!(
            wrap("año bueno", 4, 9, "**"),
            ("año **bueno**".to_string(), 6, 11)
        );
        assert_eq!(wrap("ab", 2, 2, "*"), ("ab**".to_string(), 3, 3));
        assert_eq!(wrap("abc", 3, 1, "_"), ("a_bc_".to_string(), 2, 4));
    }

    #[test]
    fn a_block_gets_a_line_of_its_own() {
        assert_eq!(insert_block("ab", 1, "X"), ("a\nX\nb".to_string(), 4));
        assert_eq!(insert_block("", 0, "X"), ("X\n".to_string(), 2));
        assert_eq!(insert_block("a\n\nb", 2, "X"), ("a\nX\nb".to_string(), 4));
    }

    #[test]
    fn enter_carries_a_list_on() {
        assert_eq!(enter("- pan", 5), Some(("- pan\n- ".to_string(), 8)));
        assert_eq!(
            enter("- [x] pan\nfin", 9),
            Some(("- [x] pan\n- [ ] \nfin".to_string(), 16))
        );
        assert_eq!(enter("a\n- ", 4), Some(("a\n".to_string(), 2)));
        assert_eq!(enter("- pan", 3), None);
        assert_eq!(enter("llano", 5), None);
    }
}
