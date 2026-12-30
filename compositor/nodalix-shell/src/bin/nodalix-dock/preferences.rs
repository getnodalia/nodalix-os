// SPDX-License-Identifier: GPL-3.0-or-later
//! Read one initial GSettings snapshot, then apply monitor events to every output.
use std::process::Command;

pub const DEFAULT_ICON: u8 = 44;
const SCHEMA: &str = "os.nodalix.dock";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Magnification {
    Subtle,
    #[default]
    Standard,
    Strong,
}

impl Magnification {
    pub fn strength(self) -> f32 {
        match self {
            Self::Subtle => 0.45,
            Self::Standard => 0.8,
            Self::Strong => 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Primary {
    #[default]
    Cycle,
    Minimize,
    Choose,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preferences {
    pub icon_size: u8,
    pub primary: Primary,
    pub magnify: bool,
    pub magnification: Magnification,
    pub labels: bool,
    pub indicators: bool,
    pub trash: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            icon_size: DEFAULT_ICON,
            primary: Primary::default(),
            magnify: true,
            magnification: Magnification::default(),
            labels: true,
            indicators: true,
            trash: true,
        }
    }
}

pub enum Change {
    IconSize(u8),
    Primary(Primary),
    Magnify(bool),
    Magnification(Magnification),
    Labels(bool),
    Indicators(bool),
    Trash(bool),
}

impl Change {
    fn parse(key: &str, raw: &str) -> Option<Self> {
        match key {
            "max-icon-size" => raw
                .parse()
                .ok()
                .filter(|v| (28..=64).contains(v))
                .map(Self::IconSize),
            "click-action" => match raw {
                "'cycle-windows'" => Some(Self::Primary(Primary::Cycle)),
                "'minimize'" => Some(Self::Primary(Primary::Minimize)),
                "'focus-or-previews'" => Some(Self::Primary(Primary::Choose)),
                _ => None,
            },
            "magnification" => match raw {
                "'subtle'" => Some(Self::Magnification(Magnification::Subtle)),
                "'standard'" => Some(Self::Magnification(Magnification::Standard)),
                "'strong'" => Some(Self::Magnification(Magnification::Strong)),
                _ => None,
            },
            "magnify" => raw.parse().ok().map(Self::Magnify),
            "show-labels" => raw.parse().ok().map(Self::Labels),
            "show-trash" => raw.parse().ok().map(Self::Trash),
            "show-indicators" => raw.parse().ok().map(Self::Indicators),
            _ => None,
        }
    }

    pub fn monitor(line: &str) -> Option<Self> {
        let (key, raw) = line.split_once(':')?;
        Self::parse(key, raw.trim())
    }
}

impl Preferences {
    pub fn apply(&mut self, change: Change) {
        match change {
            Change::Primary(v) => self.primary = v,
            Change::IconSize(v) => self.icon_size = v,
            Change::Magnification(v) => self.magnification = v,
            Change::Magnify(v) => self.magnify = v,
            Change::Labels(v) => self.labels = v,
            Change::Trash(v) => self.trash = v,
            Change::Indicators(v) => self.indicators = v,
        }
    }

    fn parse(lines: &str) -> Self {
        let mut values = Self::default();
        for line in lines.lines() {
            let mut fields = line.split_whitespace();
            let (Some(SCHEMA), Some(key), Some(raw), None) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            if let Some(change) = Change::parse(key, raw) {
                values.apply(change);
            }
        }
        values
    }

    pub fn read() -> Self {
        Command::new("gsettings")
            .args(["list-recursively", SCHEMA])
            .output()
            .ok()
            .filter(|out| out.status.success())
            .map(|out| Self::parse(&String::from_utf8_lossy(&out.stdout)))
            .unwrap_or_default()
    }
}

pub const MONITOR: [&str; 2] = ["monitor", SCHEMA];

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_or_invalid_preferences_keep_defaults() {
        for text in [
            "",
            "other magnify false",
            "os.nodalix.dock show-labels no",
            "os.nodalix.dock show-indicators false trailing",
        ] {
            assert_eq!(Preferences::parse(text), Preferences::default());
        }
    }

    #[test]
    fn monitor_keeps_unrelated_values_and_rejects_bad_sizes() {
        let mut prefs = Preferences::parse("os.nodalix.dock max-icon-size 28");
        assert_eq!(prefs.icon_size, 28);
        for line in ["show-labels: false", "max-icon-size: 64", "magnify: false"] {
            prefs.apply(Change::monitor(line).unwrap());
        }
        assert_eq!(prefs.icon_size, 64);
        assert!(prefs.indicators && !prefs.labels && !prefs.magnify);
        for bad in [
            "max-icon-size: 27",
            "max-icon-size: 65",
            "max-icon-size: -1",
            "max-icon-size: 44 px",
            "max-icon-size: 512",
            "unknown: true",
        ] {
            assert!(Change::monitor(bad).is_none());
        }
    }

    #[test]
    fn click_action_uses_the_same_quoted_values_at_startup_and_at_runtime() {
        let mut prefs = Preferences::parse("os.nodalix.dock click-action 'minimize'");
        assert_eq!(prefs.primary, Primary::Minimize);
        for bad in [
            "click-action: 'future'",
            "click-action: minimize",
            "click-action: 'minimize' extra",
        ] {
            assert!(Change::monitor(bad).is_none());
        }
        prefs.apply(Change::monitor("click-action: 'focus-or-previews'").unwrap());
        assert_eq!(prefs.primary, Primary::Choose);
        prefs.apply(Change::monitor("click-action: 'cycle-windows'").unwrap());
        assert_eq!(prefs, Preferences::default());
    }

    #[test]
    fn trash_is_visible_until_explicitly_disabled() {
        let mut prefs = Preferences::parse("");
        assert!(prefs.trash);
        prefs.apply(Change::monitor("show-trash: false").unwrap());
        assert!(!prefs.trash);
        assert!(Change::monitor("show-trash: maybe").is_none());
    }

    #[test]
    fn intensity_is_live_and_independent_of_the_switch() {
        let mut prefs = Preferences::parse("os.nodalix.dock magnification 'subtle'");
        assert_eq!(prefs.magnification, Magnification::Subtle);
        prefs.apply(Change::monitor("magnify: false").unwrap());
        prefs.apply(Change::monitor("magnification: 'strong'").unwrap());
        assert_eq!(prefs.magnification, Magnification::Strong);
        assert!(!prefs.magnify);
        assert!(Change::monitor("magnification: 'unknown'").is_none());
        assert_eq!(
            Preferences::parse("").magnification,
            Magnification::Standard
        );
        prefs.apply(Change::monitor("magnification: 'standard'").unwrap());
        prefs.apply(Change::monitor("magnify: true").unwrap());
        assert_eq!(prefs, Preferences::default());
    }

    #[test]
    fn toggles_are_independent() {
        let values = Preferences::parse(
            "os.nodalix.dock show-labels false\nos.nodalix.dock magnify true\nos.nodalix.dock show-indicators false",
        );
        assert_eq!(
            values,
            Preferences {
                magnify: true,
                labels: false,
                indicators: false,
                ..Default::default()
            }
        );
        let values = Preferences::parse("os.nodalix.dock magnify false");
        assert_eq!(
            values,
            Preferences {
                magnify: false,
                ..Default::default()
            }
        );
    }
}
