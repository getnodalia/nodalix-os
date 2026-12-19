//! What Terminal remembers between runs.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CursorShape {
    #[default]
    Block,
    Beam,
    Underline,
}

/// How the window is drawn, when the user does not want the system's choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

pub const MIN_FONT: f64 = 6.0;
pub const MAX_FONT: f64 = 48.0;
pub const MAX_SCROLLBACK: u32 = 1_000_000;

/// Ctrl+plus and Ctrl+minus: the zoom of a window, one tenth per step, kept between a third and
/// four times the size.
pub fn zoom_step(scale: f64, steps: i32) -> f64 {
    let next = scale + 0.1 * f64::from(steps);
    ((next * 10.0).round() / 10.0).clamp(0.4, 4.0)
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Size of the monospace font, in points.
    pub font_size: f64,
    /// Lines kept above the screen.
    pub scrollback: u32,
    pub cursor: CursorShape,
    pub cursor_blink: bool,
    pub appearance: Appearance,
    /// Selecting text copies it, without Ctrl+Shift+C.
    pub copy_on_select: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            font_size: 11.0,
            scrollback: 10_000,
            cursor: CursorShape::default(),
            cursor_blink: true,
            appearance: Appearance::default(),
            copy_on_select: false,
        }
    }
}

impl Settings {
    /// The settings in `text` (JSON). A file that does not parse gives the defaults, and a value
    /// that is out of range is brought into range: a broken file must never keep the app from
    /// opening.
    pub fn parse(text: &str) -> Self {
        serde_json::from_str::<Self>(text)
            .unwrap_or_default()
            .clamped()
    }

    pub fn to_text(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// The same settings with every value inside what the terminal can show.
    pub fn clamped(mut self) -> Self {
        self.font_size = if self.font_size.is_finite() {
            self.font_size.clamp(MIN_FONT, MAX_FONT)
        } else {
            Self::default().font_size
        };
        self.scrollback = self.scrollback.min(MAX_SCROLLBACK);
        self
    }

    /// `~/.config/nodalix/terminal.json`, honouring `XDG_CONFIG_HOME`.
    pub fn path(config_home: Option<&str>, home: Option<&str>) -> Option<PathBuf> {
        let base = config_home
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| {
                home.map(PathBuf::from)
                    .filter(|p| p.is_absolute())
                    .map(|h| h.join(".config"))
            })?;
        Some(base.join("nodalix").join("terminal.json"))
    }

    /// The settings stored at `file`; defaults when there is none or it is unreadable.
    pub fn load(file: &Path) -> Self {
        std::fs::read_to_string(file).map_or_else(|_| Self::default(), |t| Self::parse(&t))
    }

    /// Writes the settings through a temporary file, so a crash never leaves half a file.
    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let temp = file.with_extension("json.tmp");
        std::fs::write(&temp, self.to_text())?;
        std::fs::rename(&temp, file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_files_give_defaults() {
        assert_eq!(Settings::parse("not json"), Settings::default());
        assert_eq!(Settings::parse(""), Settings::default());
        assert_eq!(Settings::parse("[]"), Settings::default());
    }

    #[test]
    fn missing_fields_keep_their_defaults() {
        let s = Settings::parse(r#"{"font_size": 14}"#);
        assert_eq!(s.font_size, 14.0);
        assert_eq!(s.scrollback, Settings::default().scrollback);
    }

    #[test]
    fn out_of_range_values_are_brought_in() {
        let s = Settings::parse(r#"{"font_size": 900, "scrollback": 4000000000}"#);
        assert_eq!(s.font_size, MAX_FONT);
        assert_eq!(s.scrollback, MAX_SCROLLBACK);
        assert_eq!(Settings::parse(r#"{"font_size": 1}"#).font_size, MIN_FONT);
    }

    #[test]
    fn unknown_enum_values_give_defaults() {
        let s = Settings::parse(r#"{"cursor": "triangle"}"#);
        assert_eq!(s, Settings::default());
    }

    #[test]
    fn round_trips() {
        let s = Settings {
            font_size: 13.0,
            cursor: CursorShape::Beam,
            copy_on_select: true,
            ..Settings::default()
        };
        assert_eq!(Settings::parse(&s.to_text()), s);
    }

    #[test]
    fn the_file_is_in_the_config_folder() {
        assert_eq!(
            Settings::path(Some("/c"), Some("/h")),
            Some(PathBuf::from("/c/nodalix/terminal.json"))
        );
        assert_eq!(
            Settings::path(None, Some("/h")),
            Some(PathBuf::from("/h/.config/nodalix/terminal.json"))
        );
        // A relative base is not a place to write to.
        assert_eq!(
            Settings::path(Some("rel"), Some("/h")),
            Some(PathBuf::from("/h/.config/nodalix/terminal.json"))
        );
        assert_eq!(Settings::path(None, None), None);
    }

    #[test]
    fn saves_and_loads_a_file() {
        let dir = std::env::temp_dir().join(format!("terminal-core-{}", std::process::id()));
        let file = dir.join("nodalix").join("terminal.json");
        let s = Settings {
            scrollback: 123,
            ..Settings::default()
        };
        s.save(&file).unwrap();
        assert_eq!(Settings::load(&file), s);
        assert_eq!(
            Settings::load(&dir.join("missing.json")),
            Settings::default()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn zoom_stays_in_range_and_does_not_drift() {
        assert_eq!(zoom_step(1.0, 1), 1.1);
        let mut scale = 1.0;
        for _ in 0..30 {
            scale = zoom_step(scale, 1);
        }
        assert_eq!(scale, 4.0);
        for _ in 0..100 {
            scale = zoom_step(scale, -1);
        }
        assert_eq!(scale, 0.4);
    }
}
