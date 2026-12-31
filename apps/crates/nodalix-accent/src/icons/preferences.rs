// SPDX-License-Identifier: GPL-3.0-or-later
use crate::Tone;

pub const SCHEMA: &str = "os.nodalix.appearance";
pub const COLOR: &str = "app-icon-color";
pub const MODE: &str = "app-icon-mode";

/// Per-user application preferences. The desktop accent still applies to
/// folders, devices and controls when apps keep their own colours.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Style {
    pub tone: Tone,
    pub desktop_dark: bool,
    pub tint_apps: bool,
    pub forced_dark: Option<bool>,
}

impl Style {
    pub const DEFAULT: Self = Self {
        tone: Tone::NODALIX,
        desktop_dark: false,
        tint_apps: false,
        forced_dark: None,
    };

    pub fn dark(self) -> bool {
        self.forced_dark.unwrap_or(self.desktop_dark)
    }

    /// Take a single preference without disturbing the other one.
    pub fn update(&mut self, key: &str, value: &str) -> bool {
        let before = *self;
        match (key, value) {
            (COLOR, "original") => self.tint_apps = false,
            (COLOR, "accent") => self.tint_apps = true,
            (MODE, "auto") => self.forced_dark = None,
            (MODE, "light") => self.forced_dark = Some(false),
            (MODE, "dark") => self.forced_dark = Some(true),
            _ => return false,
        }
        *self != before
    }

    /// Output from gsettings list-recursively at startup or monitor afterwards.
    pub fn take_line(&mut self, line: &str) -> bool {
        let line = line
            .strip_prefix(SCHEMA)
            .and_then(|s| s.strip_prefix(' '))
            .unwrap_or(line);
        let Some((key, value)) = line.split_once(' ') else {
            return false;
        };
        self.update(key.trim_end_matches(':'), value.trim().trim_matches('\''))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_follows_both_ways_and_original_does_not_reset_the_mode() {
        let mut style = Style::default();
        assert_eq!(style, Style::DEFAULT);
        assert!(style.take_line("os.nodalix.appearance app-icon-color 'accent'"));
        assert!(!style.dark());
        style.desktop_dark = true;
        assert!(style.dark());
        assert!(style.take_line("app-icon-mode: 'light'"));
        assert!(!style.dark());
        assert!(style.take_line("app-icon-color: 'original'"));
        assert!(!style.dark() && !style.tint_apps);
        style.desktop_dark = false;
        assert!(style.take_line("app-icon-mode: 'dark'"));
        assert!(style.dark());
        for line in [
            "app-icon-mode: 'unknown'",
            "app-icon-color: 'red'",
            "other: 'auto'",
            "app-icon-mode: 'dark'",
        ] {
            assert!(!style.take_line(line));
        }
        assert!(style.dark());
        assert!(style.take_line("app-icon-mode: 'auto'"));
        assert_eq!(style, Style::default());
    }
}
