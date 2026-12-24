// SPDX-License-Identifier: GPL-3.0-or-later
//! Web addresses in a line of the terminal.

use std::ops::Range;

/// Where the addresses of `text` are: `http`, `https` and `ftp`, without the punctuation that
/// ends a sentence.
pub fn find(text: &[char]) -> Vec<Range<usize>> {
    let ends = |c: char| c.is_whitespace() || c == '\0' || "<>\"'`".contains(c);
    let starts = |at: usize, scheme: &str| {
        scheme.chars().enumerate().all(|(i, s)| {
            text.get(at + i)
                .is_some_and(|c| c.to_ascii_lowercase() == s)
        })
    };
    let mut found = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let Some(scheme) = ["https://", "http://", "ftp://"]
            .into_iter()
            .find(|s| starts(at, s))
        else {
            at += 1;
            continue;
        };
        let body = at + scheme.len();
        let mut end = body;
        while end < text.len() && !ends(text[end]) {
            end += 1;
        }
        let stop = end;
        while end > body && ".,;:!?)]".contains(text[end - 1]) {
            end -= 1;
        }
        if end > body {
            found.push(at..end);
        }
        at = stop;
    }
    found
}

/// Whether a link may be handed to the desktop: what a program prints is not trusted to name any
/// other kind of target.
pub fn allowed(url: &str) -> bool {
    let url = url.to_ascii_lowercase();
    ["http://", "https://", "ftp://", "mailto:"]
        .iter()
        .any(|p| url.starts_with(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(line: &str) -> Vec<String> {
        let text: Vec<char> = line.chars().collect();
        find(&text)
            .into_iter()
            .map(|r| text[r].iter().collect())
            .collect()
    }

    #[test]
    fn addresses_without_the_punctuation_around_them() {
        assert_eq!(
            all("See https://a.org/x?y=1, or <HTTP://b.org/>. ftp://c/d!"),
            ["https://a.org/x?y=1", "HTTP://b.org/", "ftp://c/d"]
        );
        assert_eq!(all("(https://a.org)"), ["https://a.org"]);
        assert!(all("https:// and file:///etc/passwd and http:/x").is_empty());
    }

    #[test]
    fn only_web_and_mail_are_opened() {
        assert!(allowed("HTTPS://a.org"));
        assert!(allowed("mailto:a@b.c"));
        assert!(!allowed("file:///etc/passwd"));
        assert!(!allowed("javascript:alert(1)"));
        assert!(!allowed("x-man-page://ls"));
    }
}
