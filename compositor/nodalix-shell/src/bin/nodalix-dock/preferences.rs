// SPDX-License-Identifier: GPL-3.0-or-later
//! One snapshot per change, shared by every output. Never run GSettings on a frame.
use std::process::Command;

const SCHEMA: &str = "os.nodalix.dock";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preferences {
    pub magnify: bool,
    pub labels: bool,
    pub indicators: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            magnify: true,
            labels: true,
            indicators: true,
        }
    }
}

impl Preferences {
    fn parse(lines: &str) -> Self {
        let mut values = Self::default();
        for line in lines.lines() {
            let mut fields = line.split_whitespace();
            let (Some(SCHEMA), Some(key), Some(raw), None) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            let Ok(value) = raw.parse::<bool>() else {
                continue;
            };
            match key {
                "magnify" => values.magnify = value,
                "show-labels" => values.labels = value,
                "show-indicators" => values.indicators = value,
                _ => {}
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
    fn toggles_are_independent() {
        let values = Preferences::parse(
            "os.nodalix.dock show-labels false\nos.nodalix.dock magnify true\nos.nodalix.dock show-indicators false",
        );
        assert_eq!(
            values,
            Preferences {
                magnify: true,
                labels: false,
                indicators: false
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
