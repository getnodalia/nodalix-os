//! Links between notes, written `[[Name]]` or `[[Name|words shown]]`, and web addresses.
//! Positions count characters, as a cursor does.

use crate::markdown;
use crate::store::Note;

/// Where a link goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Note(String),
    Web(String),
}

/// The link at character `at` of `line`, if the words there are one.
pub fn at(line: &str, at: usize) -> Option<Target> {
    markdown::links(line)
        .into_iter()
        .find(|link| (link.from..link.to).contains(&at))
        .map(|link| link.target)
}

/// The names of the notes `text` links to, each once. What is written in a code block is not a
/// link.
pub fn names(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let code = markdown::fenced(text);
    let lines = text.split('\n').enumerate();
    for (_, line) in lines.filter(|(number, l)| l.contains("[[") && !code.contains(number)) {
        for link in markdown::links(line) {
            if let Target::Note(name) = link.target {
                if !out.iter().any(|n| same(n, &name)) {
                    out.push(name);
                }
            }
        }
    }
    out
}

/// Two names that mean the same note.
pub fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// Whether `name` is what `note` can be called: its title or its file name.
pub fn names_note(name: &str, note: &Note) -> bool {
    same(name, &note.title)
        || note
            .path
            .file_stem()
            .is_some_and(|stem| same(name, &stem.to_string_lossy()))
}

/// The note `name` means: one in `folder` before one elsewhere.
pub fn resolve<'a>(notes: &'a [Note], name: &str, folder: &str) -> Option<&'a Note> {
    notes
        .iter()
        .filter(|n| names_note(name, n))
        .min_by_key(|n| n.folder != folder)
}

/// `text` with its links to `old` pointing to `new`. `None` when it has none.
pub fn retarget(text: &str, old: &str, new: &str) -> Option<String> {
    let mut changed = false;
    let code = markdown::fenced(text);
    let lines: Vec<String> = text
        .split('\n')
        .enumerate()
        .map(|(number, line)| {
            if code.contains(&number) {
                return line.to_string();
            }
            let mut chars: Vec<char> = line.chars().collect();
            // From the end, so that the positions before stay true.
            for link in markdown::links(line).into_iter().rev() {
                let Target::Note(name) = &link.target else {
                    continue;
                };
                if !same(name, old) {
                    continue;
                }
                let from = link.from + 2;
                let to = from
                    + chars[from..link.to - 2]
                        .iter()
                        .position(|c| *c == '|')
                        .unwrap_or(link.to - 2 - from);
                chars.splice(from..to, new.chars());
                changed = true;
            }
            chars.into_iter().collect()
        })
        .collect();
    changed.then(|| lines.join("\n"))
}

/// The name being typed after `[[`, with the character where it starts, when the cursor is in a
/// link that is not closed yet.
pub fn typing(text: &str, cursor: usize) -> Option<(usize, String)> {
    let before: Vec<char> = text.chars().take(cursor).collect();
    let line = before.iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1);
    let open = before[line..].windows(2).rposition(|w| w == ['[', '['])? + line + 2;
    let name = &before[open..];
    if name.iter().any(|c| matches!(c, '[' | ']' | '|')) {
        return None;
    }
    Some((open, name.iter().collect()))
}

/// Writes `name` as the link that was being typed from `start` to `cursor`, closing it. Returns
/// the text and where the cursor goes.
pub fn complete(text: &str, start: usize, cursor: usize, name: &str) -> (String, usize) {
    let byte = |at: usize| text.char_indices().nth(at).map_or(text.len(), |(b, _)| b);
    let (from, mut to) = (byte(start), byte(cursor));
    // The closing signs may be there already.
    if text[to..].starts_with("]]") {
        to += 2;
    }
    let mut out = text.to_string();
    out.replace_range(from..to, &format!("{name}]]"));
    (out, start + name.chars().count() + 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_found_where_they_are_written() {
        let line =
            "Ñ [[Viaje a Lisboa]] y [[b|así]], https://nodalia.es/x. `[[no]]` [web](https://a.b)";
        assert_eq!(at(line, 2), Some(Target::Note("Viaje a Lisboa".into())));
        assert_eq!(at(line, 1), None);
        assert_eq!(at(line, 24), Some(Target::Note("b".into())));
        let web = line.chars().position(|c| c == 'h').unwrap();
        assert_eq!(
            at(line, web),
            Some(Target::Web("https://nodalia.es/x".into()))
        );
        let code = line
            .find("`[[no")
            .map(|b| line[..b].chars().count() + 4)
            .unwrap();
        assert_eq!(at(line, code), None);
        let named = line
            .find("[web]")
            .map(|b| line[..b].chars().count() + 1)
            .unwrap();
        assert_eq!(at(line, named), Some(Target::Web("https://a.b".into())));
        assert_eq!(names(line), ["Viaje a Lisboa", "b"]);
    }

    #[test]
    fn links_follow_a_note_that_changes_its_name() {
        let text = "a [[Uno]] b [[uno|el uno]]\n[[Dos]]";
        assert_eq!(
            retarget(text, "Uno", "Primero").as_deref(),
            Some("a [[Primero]] b [[Primero|el uno]]\n[[Dos]]")
        );
        assert_eq!(retarget(text, "Tres", "x"), None);
    }

    #[test]
    fn what_is_written_in_a_code_block_is_not_a_link() {
        let text = "see [[Old]]\n```\n[[Old]] [[Other]]\n```";
        assert_eq!(names(text), ["Old"]);
        assert_eq!(
            retarget(text, "Old", "New").as_deref(),
            Some("see [[New]]\n```\n[[Old]] [[Other]]\n```")
        );
        assert_eq!(retarget("```\n[[Old]]\n```", "Old", "New"), None);
    }

    #[test]
    fn a_link_being_typed_is_completed() {
        let text = "ver [[Li y más";
        assert_eq!(typing(text, 8), Some((6, "Li".to_string())));
        assert_eq!(typing(text, 4), None);
        assert_eq!(typing("[[a]] b", 7), None);
        assert_eq!(typing("[[a\nb", 5), None);
        assert_eq!(
            complete(text, 6, 8, "Lisboa"),
            ("ver [[Lisboa]] y más".to_string(), 14)
        );
        assert_eq!(complete("[[L]]", 2, 3, "Lima"), ("[[Lima]]".to_string(), 8));
    }
}
