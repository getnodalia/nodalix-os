// SPDX-License-Identifier: GPL-3.0-or-later
//! One vocabulary for Settings, the window engine, the shell and the apps.
use nodalia_theme::Accent;

pub mod icons;

/// Label, org.gnome.desktop.interface key value, and reference sRGB swatch.
pub const ACCENTS: [(&str, &str, &str); 9] = [
    ("Blue", "blue", "#3584e4"),
    ("Teal", "teal", "#2190a4"),
    ("Green", "green", "#3a944a"),
    ("Yellow", "yellow", "#c88800"),
    ("Orange", "orange", "#ed5b00"),
    ("Red", "red", "#e62d42"),
    ("Pink", "pink", "#d56199"),
    ("Purple", "purple", "#9141ac"),
    ("Slate", "slate", "#6f8396"),
];

/// Only indices from the desktop's nine choices can be constructed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Tone(usize);

impl Default for Tone {
    fn default() -> Self {
        Self::NODALIX
    }
}

impl Tone {
    pub const NODALIX: Self = Self(1);

    pub fn from_key(key: &str) -> Option<Self> {
        ACCENTS.iter().position(|entry| entry.1 == key).map(Self)
    }

    pub fn key(self) -> &'static str {
        ACCENTS[self.0].1
    }
    pub fn label(self) -> &'static str {
        ACCENTS[self.0].0
    }

    /// The NDL ramps already include hover, pressed, focus, selection, text
    /// and high contrast variants. Keep status and destructive colours separate.
    pub fn token(self) -> Accent {
        match self.key() {
            "blue" => Accent::Vortia,
            "green" => Accent::Celdas,
            "yellow" => Accent::Orbe,
            "orange" => Accent::Pluma,
            "red" => Accent::Buzon,
            "pink" => Accent::Abaco,
            "purple" => Accent::Trama,
            "slate" => Accent::Papel,
            _ => Accent::Nodalix,
        }
    }

    pub fn rgb(self) -> [u8; 3] {
        let [_, r, g, b] = u32::from_str_radix(&ACCENTS[self.0].2[1..], 16)
            .expect("static desktop swatch")
            .to_be_bytes();
        [r, g, b]
    }

    /// The appearance portal gives sRGB components in [0,1]. Negative
    /// values denote an unavailable accent and must not select a colour.
    pub fn from_rgb(rgb: [f64; 3]) -> Option<Self> {
        if !rgb.iter().all(|c| (0.0..=1.0).contains(c)) {
            return None;
        }
        let target = rgb.map(|c| (c * 255.0).round() as i32);
        (0..ACCENTS.len()).map(Self).min_by_key(|tone| {
            let [r, g, b] = tone.rgb().map(i32::from);
            (target[0] - r).pow(2) + (target[1] - g).pow(2) + (target[2] - b).pow(2)
        })
    }

    pub fn monitor_line(line: &str) -> Option<Self> {
        let (key, value) = line.split_once(':')?;
        (key.trim() == "accent-color").then_some(())?;
        Self::from_key(value.trim().trim_matches('\''))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodalia_theme::{Mode, Rgba};

    #[test]
    fn every_accent_round_trips_and_invalid_portal_colours_are_ignored() {
        for (label, key, _) in ACCENTS {
            let tone = Tone::from_key(key).unwrap();
            assert_eq!(tone.label(), label);
            assert_eq!(
                Tone::monitor_line(&format!("accent-color: '{key}'")),
                Some(tone)
            );
            assert_eq!(
                Tone::from_rgb(tone.rgb().map(|n| f64::from(n) / 255.)),
                Some(tone)
            );
        }
        for value in [-1., 1.1, f64::INFINITY, f64::NAN] {
            assert!(Tone::from_rgb([0.3, value, 0.5]).is_none());
        }
        for line in [
            "icon-theme: 'red'",
            "accent-color: 'unknown'",
            "purple",
            "accent-color: ''",
        ] {
            assert!(Tone::monitor_line(line).is_none());
        }
    }

    fn luminance(c: Rgba) -> f64 {
        let [r, g, b] = [c.r, c.g, c.b].map(|n| {
            let f = f64::from(n) / 255.;
            if f <= 0.04045 {
                f / 12.92
            } else {
                ((f + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    #[test]
    fn each_mode_has_distinct_readable_ramps_and_preserves_status_colours() {
        for mode in Mode::ALL {
            let mut used = Vec::new();
            for (_, key, _) in ACCENTS {
                let p = mode.palette_with(Tone::from_key(key).unwrap().token());
                assert_eq!(p.status_danger_fg, mode.palette().status_danger_fg);
                assert_eq!(p.status_warning_fg, mode.palette().status_warning_fg);
                assert_eq!(p.status_success_fg, mode.palette().status_success_fg);
                assert!(!used.contains(&p.accent_default));
                used.push(p.accent_default);
                let a = luminance(p.accent_text);
                let b = luminance(p.surface_panel);
                let contrast = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                assert!(contrast >= 4.5, "{mode:?} {key} {contrast}");
            }
        }
    }
}
