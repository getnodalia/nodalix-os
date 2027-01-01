//! The little Markdown Notes draws as you write: which characters of a line are what, and what
//! Enter does in a list.

use std::collections::HashSet;

use crate::links::Target;
use crate::{attach, table};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// Heading of level 1 to 3.
    Heading(u8),
    Bold,
    Italic,
    Code,
    /// The words of a link, to a note or the web.
    Link,
    /// `==marked like this==`.
    Highlight,
    /// `~~struck out~~`.
    Strike,
    /// The signs themselves (`#`, `**`, `- [ ]`), drawn faintly.
    Mark,
    Quote,
    /// The text of a ticked item.
    Done,
}

/// A style from one character of the line to another (not included).
pub type Span = (usize, usize, Style);

/// The box of a checklist item: where its `[ ]` starts, in characters, and whether it is ticked.
pub fn checkbox(line: &str) -> Option<(usize, bool)> {
    let indent = line.chars().take_while(|c| *c == ' ' || *c == '\t').count();
    let rest: String = line.chars().skip(indent).take(6).collect();
    let mut chars = rest.chars();
    let bullet = chars.next()?;
    let inside: Vec<char> = chars.collect();
    if !matches!(bullet, '-' | '*') || inside.len() < 4 {
        return None;
    }
    match inside[..4] {
        [' ', '[', mark, ']'] if matches!(mark, ' ' | 'x' | 'X') => Some((indent + 2, mark != ' ')),
        _ => None,
    }
}

/// Spans of `text` between two copies of `sign`, with the signs marked.
fn delimited(chars: &[char], sign: &[char], style: Style, used: &mut [bool], out: &mut Vec<Span>) {
    let n = sign.len();
    let at = |i: usize, used: &[bool]| {
        i + n <= chars.len() && chars[i..i + n] == *sign && !used[i..i + n].iter().any(|u| *u)
    };
    let mut i = 0;
    while i < chars.len() {
        if !at(i, used) || chars.get(i + n).is_none_or(|c| c.is_whitespace()) {
            i += 1;
            continue;
        }
        // An underscore inside a word is a name, not emphasis.
        if sign == ['_'] && i > 0 && chars[i - 1].is_alphanumeric() {
            i += 1;
            continue;
        }
        let end = (i + n + 1..chars.len()).find(|&j| at(j, used) && !chars[j - 1].is_whitespace());
        let Some(end) = end else {
            i += n;
            continue;
        };
        out.push((i, i + n, Style::Mark));
        out.push((i + n, end, style));
        out.push((end, end + n, Style::Mark));
        for slot in used.iter_mut().take(end + n).skip(i) {
            *slot = true;
        }
        i = end + n;
    }
}

/// A link of a line: the characters that show it and where it goes.
pub struct Link {
    pub from: usize,
    pub to: usize,
    pub target: Target,
}

/// The links of one line. None are found inside `code`.
pub fn links(line: &str) -> Vec<Link> {
    let chars: Vec<char> = line.chars().collect();
    let mut used = vec![false; chars.len()];
    delimited(&chars, &['`'], Style::Code, &mut used, &mut Vec::new());
    find_links(&chars, &mut used, &mut Vec::new())
}

/// Finds `[[note]]`, `[words](address)` and bare web addresses, marking their signs.
fn find_links(chars: &[char], used: &mut [bool], out: &mut Vec<Span>) -> Vec<Link> {
    let mut found = Vec::new();
    let text = |from: usize, to: usize| chars[from..to].iter().collect::<String>();
    let next = |from: usize, what: char| (from..chars.len()).find(|&i| chars[i] == what);
    let web = |from: usize| {
        let rest: String = chars[from..chars.len().min(from + 8)].iter().collect();
        rest.starts_with("https://") || rest.starts_with("http://")
    };
    let mut i = 0;
    while i < chars.len() {
        if used[i] {
            i += 1;
            continue;
        }
        // The characters shown as the link, where the whole of it ends, and where it goes.
        let mut link = None;
        if i > 0 && chars[i - 1] == '!' && chars[i] == '[' {
            // A picture, not a link.
        } else if chars[i..].starts_with(&['[', '[']) {
            if let Some(end) = next(i + 2, ']') {
                let inside = text(i + 2, end);
                if chars.get(end + 1) == Some(&']') && !inside.contains('[') {
                    let (name, shown) = match inside.split_once('|') {
                        Some((name, _)) => (name.to_string(), i + 3 + name.chars().count()),
                        None => (inside.clone(), i + 2),
                    };
                    if !name.trim().is_empty() && shown < end {
                        let target = Target::Note(name.trim().to_string());
                        link = Some((shown, end, end + 2, target));
                    }
                }
            }
        } else if chars[i] == '[' {
            if let Some(close) = next(i + 1, ']') {
                if close > i + 1 && chars.get(close + 1) == Some(&'(') && web(close + 2) {
                    if let Some(end) = next(close + 2, ')') {
                        let target = Target::Web(text(close + 2, end));
                        link = Some((i + 1, close, end + 1, target));
                    }
                }
            }
        } else if web(i) && (i == 0 || !chars[i - 1].is_alphanumeric()) {
            let mut end = (i..chars.len())
                .find(|&j| chars[j].is_whitespace() || matches!(chars[j], '<' | '>' | '"'))
                .unwrap_or(chars.len());
            while matches!(chars[end - 1], '.' | ',' | ';' | ':' | ')' | '!' | '?') {
                end -= 1;
            }
            link = Some((i, end, end, Target::Web(text(i, end))));
        }
        let Some((from, to, end, target)) = link else {
            i += 1;
            continue;
        };
        if i < from {
            out.push((i, from, Style::Mark));
        }
        out.push((from, to, Style::Link));
        if to < end {
            out.push((to, end, Style::Mark));
        }
        for slot in used.iter_mut().take(end).skip(i) {
            *slot = true;
        }
        found.push(Link {
            from: i,
            to: end,
            target,
        });
        i = end;
    }
    found
}

/// The lines of the code blocks, their fences included: what is on them is only text.
pub fn fenced(text: &str) -> HashSet<usize> {
    // The ticks that opened the block being read, if one is.
    let mut open = None;
    let mut out = HashSet::new();
    for (number, line) in text.split('\n').enumerate() {
        let line = line.trim_start();
        let rest = line.trim_start_matches('`');
        let ticks = line.len() - rest.len();
        if let Some(length) = open {
            out.insert(number);
            if ticks >= length && rest.trim().is_empty() {
                open = None;
            }
        } else if ticks >= 3 && !rest.contains('`') {
            out.insert(number);
            open = Some(ticks);
        }
    }
    out
}

/// What to draw on one line.
pub fn spans(line: &str) -> Vec<Span> {
    let chars: Vec<char> = line.chars().collect();
    let mut out = Vec::new();
    if chars.is_empty() {
        return out;
    }
    let hashes = chars.iter().take_while(|c| **c == '#').count();
    if (1..=6).contains(&hashes) && chars.get(hashes) == Some(&' ') {
        out.push((0, hashes + 1, Style::Mark));
        out.push((0, chars.len(), Style::Heading(hashes.min(3) as u8)));
        return out;
    }
    let mut used = vec![false; chars.len()];
    if let Some((at, done)) = checkbox(line) {
        let end = at + 3;
        out.push((at - 2, end, Style::Mark));
        for slot in used.iter_mut().take(end) {
            *slot = true;
        }
        // The space after the box is not struck through.
        if done && end + 1 < chars.len() {
            out.push((end + 1, chars.len(), Style::Done));
        }
    } else if chars.starts_with(&['>', ' ']) {
        out.push((0, 2, Style::Mark));
        out.push((0, chars.len(), Style::Quote));
    } else {
        // A bullet's sign is not the start of emphasis.
        let indent = chars.iter().take_while(|c| c.is_whitespace()).count();
        if matches!(chars.get(indent), Some('-' | '*')) && chars.get(indent + 1) == Some(&' ') {
            out.push((indent, indent + 1, Style::Mark));
            used[indent] = true;
        }
    }
    delimited(&chars, &['`'], Style::Code, &mut used, &mut out);
    find_links(&chars, &mut used, &mut out);
    delimited(&chars, &['*', '*'], Style::Bold, &mut used, &mut out);
    delimited(&chars, &['=', '='], Style::Highlight, &mut used, &mut out);
    delimited(&chars, &['~', '~'], Style::Strike, &mut used, &mut out);
    delimited(&chars, &['*'], Style::Italic, &mut used, &mut out);
    delimited(&chars, &['_'], Style::Italic, &mut used, &mut out);
    out
}

/// A note as it goes to the printer: Pango markup, with the signs turned into what they mean.
pub fn printed(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let code = fenced(text);
    let shown = |number: usize| {
        if code.contains(&number) {
            format!("<tt>{}</tt>", escaped(lines[number]))
        } else {
            printed_shown(lines[number])
        }
    };
    let mut out = Vec::new();
    let mut next = 0;
    for found in table::tables(text) {
        out.extend((next..found.from).map(shown));
        for line in table::plain(&found) {
            out.push(format!("<tt>{}</tt>", escaped(&line)));
        }
        next = found.to;
    }
    out.extend((next..lines.len()).map(shown));
    out.join("\n")
}

/// A line as it is printed. Pictures and drawings are not on paper yet, nor are their addresses.
fn printed_shown(line: &str) -> String {
    if attach::picture(line).is_some() {
        String::new()
    } else {
        printed_line(line)
    }
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn printed_line(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let found = spans(line);
    let indent = chars
        .iter()
        .take_while(|c| **c == ' ' || **c == '\t')
        .count();
    // What stands in front of the text, and where the text starts.
    let (lead, from) = if let Some((at, done)) = checkbox(line) {
        // Squares that every text font has: the ballot boxes are in few.
        let box_sign = if done { "■ " } else { "□ " };
        (format!("{}{box_sign}", &line[..indent]), at + 4)
    } else if chars.starts_with(&['>', ' ']) {
        ("    ".to_string(), 2)
    } else if matches!(chars.get(indent), Some('-' | '*')) && chars.get(indent + 1) == Some(&' ') {
        (format!("{}• ", &line[..indent]), indent + 2)
    } else {
        (String::new(), 0)
    };
    // The styles of each character that is printed.
    let styles = |at: usize| -> Vec<Style> {
        found
            .iter()
            .filter(|(a, b, _)| (*a..*b).contains(&at))
            .map(|s| s.2)
            .collect()
    };
    let mut out = lead;
    let mut run: (Vec<Style>, String) = (Vec::new(), String::new());
    for (at, c) in chars.iter().enumerate().skip(from) {
        let here = styles(at);
        if here.contains(&Style::Mark) {
            continue;
        }
        if here != run.0 {
            out.push_str(&tagged(&run.0, &run.1));
            run = (here, String::new());
        }
        match c {
            '&' => run.1.push_str("&amp;"),
            '<' => run.1.push_str("&lt;"),
            '>' => run.1.push_str("&gt;"),
            c => run.1.push(*c),
        }
    }
    out.push_str(&tagged(&run.0, &run.1));
    out
}

/// `text` inside the tags of its styles.
fn tagged(styles: &[Style], text: &str) -> String {
    let mut out = text.to_string();
    if out.is_empty() {
        return out;
    }
    for style in styles {
        let (open, close) = match style {
            Style::Heading(1) => (r#"<span size="x-large" weight="bold">"#, "</span>"),
            Style::Heading(2) => (r#"<span size="large" weight="bold">"#, "</span>"),
            Style::Heading(_) | Style::Bold => ("<b>", "</b>"),
            Style::Italic | Style::Quote => ("<i>", "</i>"),
            Style::Link => ("<u>", "</u>"),
            Style::Code => ("<tt>", "</tt>"),
            Style::Done | Style::Strike => ("<s>", "</s>"),
            Style::Highlight => (r##"<span background="#fff0a0">"##, "</span>"),
            Style::Mark => continue,
        };
        out = format!("{open}{out}{close}");
    }
    out
}

/// What Enter at the end of `line` should do in a list.
#[derive(Debug, PartialEq, Eq)]
pub enum Enter {
    /// Start the next line with this.
    Continue(String),
    /// The item was empty: take its sign away and end the list.
    End,
}

pub fn enter(line: &str) -> Option<Enter> {
    let indent: String = line
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();
    let rest = &line[indent.len()..];
    let (sign, next) = if let Some((_, _)) = checkbox(line) {
        (6.min(rest.len()), format!("{}[ ] ", &rest[..2]))
    } else if rest.starts_with("- ") || rest.starts_with("* ") || rest.starts_with("> ") {
        (2, rest[..2].to_string())
    } else {
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        if digits == 0 || digits > 6 || !rest[digits..].starts_with(". ") {
            return None;
        }
        let number: u32 = rest[..digits].parse().ok()?;
        (digits + 2, format!("{}. ", number + 1))
    };
    if rest.get(sign..).is_none_or(|text| text.trim().is_empty()) {
        Some(Enter::End)
    } else {
        Some(Enter::Continue(format!("{indent}{next}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(line: &str, style: Style) -> Vec<String> {
        spans(line)
            .into_iter()
            .filter(|s| s.2 == style)
            .map(|(a, b, _)| line.chars().skip(a).take(b - a).collect())
            .collect()
    }

    #[test]
    fn emphasis_is_found_between_its_signs() {
        let line = "Ñ **bold** and *slanted* and `co*de` in a_file_name";
        assert_eq!(text_of(line, Style::Bold), ["bold"]);
        assert_eq!(text_of(line, Style::Italic), ["slanted"]);
        assert_eq!(text_of(line, Style::Code), ["co*de"]);
        assert!(spans("2 * 3 * 4").is_empty());
        assert!(spans("**").is_empty());
    }

    #[test]
    fn highlighting_and_striking_out() {
        let line = "a ==marked== and ~~gone~~ but a == b";
        assert_eq!(text_of(line, Style::Highlight), ["marked"]);
        assert_eq!(text_of(line, Style::Strike), ["gone"]);
        assert!(printed(line).contains("<s>gone</s>"));
    }

    #[test]
    fn headings_lists_and_boxes() {
        assert_eq!(text_of("## Two", Style::Heading(2)), ["## Two"]);
        assert!(spans("#not").is_empty());
        assert_eq!(checkbox("  - [x] done"), Some((4, true)));
        assert_eq!(checkbox("- [ ] open"), Some((2, false)));
        assert_eq!(checkbox("- [y] no"), None);
        assert_eq!(checkbox("-"), None);
        assert_eq!(text_of("- [x] done", Style::Done), ["done"]);
    }

    #[test]
    fn a_printed_note_shows_no_signs() {
        assert_eq!(
            printed("# Title\n## Part"),
            "<span size=\"x-large\" weight=\"bold\">Title</span>\n\
             <span size=\"large\" weight=\"bold\">Part</span>"
        );
        assert_eq!(printed("a **b** *c* `d`"), "a <b>b</b> <i>c</i> <tt>d</tt>");
        assert_eq!(
            printed("- milk\n  - [ ] eggs\n- [x] bread\n> said"),
            "• milk\n  □ eggs\n■ <s>bread</s>\n    <i>said</i>"
        );
        // What is typed is never read as markup.
        assert_eq!(printed("a < b & c\n\n"), "a &lt; b &amp; c\n\n");
        assert_eq!(printed("a\n![](adjuntos/b.png)\nc"), "a\n\nc");
        assert_eq!(
            printed("x\n| a<b |\n|---|\n| c |\ny"),
            "x\n<tt>a&lt;b</tt>\n<tt>───</tt>\n<tt>c</tt>\ny"
        );
    }

    #[test]
    fn enter_carries_a_list_on_and_ends_it_when_empty() {
        let next = |s: &str| Some(Enter::Continue(s.to_string()));
        assert_eq!(enter("- milk"), next("- "));
        assert_eq!(enter("  - [x] milk"), next("  - [ ] "));
        assert_eq!(enter("9. nine"), next("10. "));
        assert_eq!(enter("- "), Some(Enter::End));
        assert_eq!(enter("- [ ] "), Some(Enter::End));
        assert_eq!(enter("- [ ]"), Some(Enter::End));
        assert_eq!(enter("plain"), None);
        assert_eq!(enter("2027 was"), None);
    }

    #[test]
    fn a_code_block_closes_only_on_a_fence_as_long_as_its_own() {
        let lines = |text: &str| {
            let mut out: Vec<usize> = fenced(text).into_iter().collect();
            out.sort_unstable();
            out
        };
        // A shorter fence inside, and one with words after it, are part of the code.
        assert_eq!(lines("````\n```\nin\n````\nout"), [0, 1, 2, 3]);
        assert_eq!(lines("```\n``` no\nin\n```\nout"), [0, 1, 2, 3]);
        assert_eq!(lines("```rust\nin\n````  \nout"), [0, 1, 2]);
        // Three ticks closed on their own line are words, not the start of a block.
        assert!(lines("```code``` here\nout").is_empty());
    }

    #[test]
    fn what_is_fenced_is_printed_as_it_is_written() {
        let text = "```\n# **no**\n```\n**yes**";
        assert_eq!(
            fenced(text),
            [0, 1, 2]
                .into_iter()
                .collect::<std::collections::HashSet<_>>()
        );
        // A fence left open runs to the end.
        assert_eq!(fenced("a\n```\nb").len(), 2);
        let printed = printed(text);
        assert!(printed.contains("<tt># **no**</tt>"), "{printed}");
        assert!(printed.ends_with("<b>yes</b>"), "{printed}");
    }
}
