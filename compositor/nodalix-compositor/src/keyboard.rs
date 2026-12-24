// SPDX-License-Identifier: GPL-3.0-or-later
//! The keyboard layout: `XKB_DEFAULT_*` if set, otherwise the one chosen in Settings.

use std::process::Command;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Layout {
    pub layout: String,
    pub variant: String,
}

/// Reads the first XKB entry of `org.gnome.desktop.input-sources sources` as
/// `gsettings` prints it: `[('xkb', 'es+winkeys'), ('ibus', 'pinyin')]`.
pub fn parse_sources(text: &str) -> Option<Layout> {
    let entry = text.split("('xkb', '").nth(1)?.split('\'').next()?;
    let (layout, variant) = entry.split_once('+').unwrap_or((entry, ""));
    let valid = |part: &str| {
        part.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
    };
    (!layout.is_empty() && valid(layout) && valid(variant)).then(|| Layout {
        layout: layout.into(),
        variant: variant.into(),
    })
}

/// An empty layout lets xkbcommon read the environment and fall back to `us`.
pub fn chosen() -> Layout {
    if std::env::var_os("XKB_DEFAULT_LAYOUT").is_some() {
        return Layout::default();
    }
    Command::new("gsettings")
        .args(["get", "org.gnome.desktop.input-sources", "sources"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| parse_sources(&String::from_utf8_lossy(&output.stdout)))
        .unwrap_or_default()
}

/// One number of the desktop's keyboard settings, as `gsettings` prints it: `uint32 500`.
fn parse_number(text: &str) -> Option<i32> {
    text.split_whitespace().next_back()?.parse().ok()
}

fn number(key: &str) -> Option<i32> {
    Command::new("gsettings")
        .args(["get", "org.gnome.desktop.peripherals.keyboard", key])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| parse_number(&String::from_utf8_lossy(&output.stdout)))
}

/// How long a key waits before repeating, in milliseconds, and how often it then does so,
/// a second.
pub fn repeat() -> (i32, i32) {
    let delay = number("delay").filter(|ms| (100..=2000).contains(ms));
    let interval = number("repeat-interval").filter(|ms| (10..=1000).contains(ms));
    (delay.unwrap_or(500), 1000 / interval.unwrap_or(30))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_first_xkb_source() {
        let layout = parse_sources("[('xkb', 'es'), ('xkb', 'us')]\n").unwrap();
        assert_eq!(
            layout,
            Layout {
                layout: "es".into(),
                variant: String::new()
            }
        );
    }

    #[test]
    fn keeps_the_variant() {
        let layout = parse_sources("[('ibus', 'pinyin'), ('xkb', 'us+intl')]").unwrap();
        assert_eq!(
            layout,
            Layout {
                layout: "us".into(),
                variant: "intl".into()
            }
        );
    }

    #[test]
    fn nothing_usable_gives_nothing() {
        assert_eq!(parse_sources("@a(ss) []"), None);
        assert_eq!(parse_sources("[('xkb', '../x')]"), None);
    }

    #[test]
    fn reads_a_number_with_its_type() {
        assert_eq!(parse_number("uint32 500\n"), Some(500));
        assert_eq!(parse_number("30"), Some(30));
        assert_eq!(parse_number(""), None);
    }
}
