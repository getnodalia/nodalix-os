// SPDX-License-Identifier: GPL-3.0-or-later
//! The colours a terminal is painted with: the sixteen a theme gives, the rest of the 256 that
//! follow from them by rule, and the ones a program changed.

use alacritty_terminal::term::color;
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Colors {
    pub foreground: Rgb,
    pub background: Rgb,
    pub cursor: Rgb,
    /// The eight colours and their bright versions.
    pub ansi: [Rgb; 16],
}

const fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    Rgb { r, g, b }
}

impl Default for Colors {
    /// White on black, until the theme is read.
    fn default() -> Self {
        let dim = [0u8, 205];
        let mut ansi = [rgb(0, 0, 0); 16];
        for (i, color) in ansi.iter_mut().enumerate() {
            let level = if i < 8 { dim[1] } else { 255 };
            let pick = |bit: usize| if i & bit != 0 { level } else { 0 };
            *color = rgb(pick(1), pick(2), pick(4));
        }
        Self {
            foreground: rgb(229, 229, 229),
            background: rgb(0, 0, 0),
            cursor: rgb(229, 229, 229),
            ansi,
        }
    }
}

/// `a` moved `t` of the way toward `b`.
pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let lerp = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    rgb(lerp(a.r, b.r), lerp(a.g, b.g), lerp(a.b, b.b))
}

/// How light a colour looks, from 0 to 255.
pub fn luma(c: Rgb) -> f32 {
    0.2126 * f32::from(c.r) + 0.7152 * f32::from(c.g) + 0.0722 * f32::from(c.b)
}

/// What a theme has to say for a whole palette to follow.
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    pub text: Rgb,
    pub background: Rgb,
    /// A surface a step away from the background: the other end of "black" and "white".
    pub raised: Rgb,
    pub red: Rgb,
    pub green: Rgb,
    pub yellow: Rgb,
    pub blue: Rgb,
    pub cyan: Rgb,
    pub accent: Rgb,
}

impl Colors {
    pub fn from_theme(theme: Theme) -> Self {
        let Theme {
            text,
            background,
            raised,
            red,
            green,
            yellow,
            blue,
            cyan,
            accent,
        } = theme;
        let magenta = mix(red, blue, 0.5);
        // "Black" and "white" are the dark and the light of the two ends, so they keep their
        // meaning in both modes.
        let (dark, light) = if luma(text) < luma(raised) {
            (text, raised)
        } else {
            (raised, text)
        };
        let normal = [dark, red, green, yellow, blue, magenta, cyan, light];
        // Bright is the same hue pushed toward the text: lighter on dark, darker on light.
        let toward = if luma(background) < 128.0 { text } else { dark };
        let mut ansi = [text; 16];
        for (i, color) in normal.into_iter().enumerate() {
            ansi[i] = color;
            ansi[8 + i] = mix(color, toward, 0.28);
        }
        // Bright black must stay readable on the background: shells use it for hints.
        ansi[8] = mix(background, text, 0.5);
        Self {
            foreground: text,
            background,
            cursor: accent,
            ansi,
        }
    }

    /// One of the 256 colours: the theme's sixteen, a cube of 216, then 24 greys.
    pub fn indexed(&self, index: u8) -> Rgb {
        match index {
            0..=15 => self.ansi[usize::from(index)],
            16..=231 => {
                let index = index - 16;
                let level = |v: u8| if v == 0 { 0 } else { 55 + 40 * v };
                rgb(level(index / 36), level(index / 6 % 6), level(index % 6))
            }
            232..=255 => {
                let grey = 8 + 10 * (index - 232);
                rgb(grey, grey, grey)
            }
        }
    }

    /// The colour a program asked about: 0 to 255, then the text, the background and the cursor.
    pub fn get(&self, index: usize) -> Rgb {
        match u8::try_from(index) {
            Ok(index) => self.indexed(index),
            Err(_) if index == NamedColor::Background as usize => self.background,
            Err(_) if index == NamedColor::Cursor as usize => self.cursor,
            Err(_) => self.foreground,
        }
    }

    /// The colour of a cell, with what the program changed (`set`) taking over.
    pub fn resolve(&self, color: Color, set: &color::Colors) -> Rgb {
        match color {
            Color::Spec(rgb) => rgb,
            Color::Indexed(i) => set[usize::from(i)].unwrap_or_else(|| self.indexed(i)),
            Color::Named(named) => set[named].unwrap_or_else(|| self.named(named)),
        }
    }

    fn named(&self, named: NamedColor) -> Rgb {
        let dim = |c: Rgb| mix(c, self.background, 0.35);
        match named {
            NamedColor::Foreground | NamedColor::BrightForeground => self.foreground,
            NamedColor::Background => self.background,
            NamedColor::Cursor => self.cursor,
            NamedColor::DimForeground => dim(self.foreground),
            NamedColor::DimBlack => dim(self.ansi[0]),
            NamedColor::DimRed => dim(self.ansi[1]),
            NamedColor::DimGreen => dim(self.ansi[2]),
            NamedColor::DimYellow => dim(self.ansi[3]),
            NamedColor::DimBlue => dim(self.ansi[4]),
            NamedColor::DimMagenta => dim(self.ansi[5]),
            NamedColor::DimCyan => dim(self.ansi[6]),
            NamedColor::DimWhite => dim(self.ansi[7]),
            other => self.ansi[(other as usize).min(15)],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixing_is_linear_and_black_is_darker_than_white() {
        let (black, white) = (rgb(0, 0, 0), rgb(255, 255, 255));
        assert_eq!(mix(black, white, 0.0), black);
        assert_eq!(mix(black, white, 1.0), white);
        assert_eq!(mix(black, white, 0.5), rgb(128, 128, 128));
        assert!(luma(black) < luma(white));
    }

    #[test]
    fn black_stays_dark_and_white_light_in_both_modes() {
        let theme = |text, background, raised| {
            Colors::from_theme(Theme {
                text,
                background,
                raised,
                red: rgb(200, 0, 0),
                green: rgb(0, 200, 0),
                yellow: rgb(200, 200, 0),
                blue: rgb(0, 0, 200),
                cyan: rgb(0, 200, 200),
                accent: rgb(1, 2, 3),
            })
        };
        let light = theme(rgb(20, 20, 20), rgb(250, 250, 250), rgb(240, 240, 240));
        let dark = theme(rgb(235, 235, 235), rgb(10, 10, 10), rgb(30, 30, 30));
        for colors in [light, dark] {
            assert!(luma(colors.ansi[0]) < luma(colors.ansi[7]));
            assert_eq!(colors.cursor, rgb(1, 2, 3));
        }
    }

    #[test]
    fn the_cube_and_the_greys() {
        let colors = Colors::default();
        assert_eq!(colors.indexed(16), rgb(0, 0, 0));
        assert_eq!(colors.indexed(231), rgb(255, 255, 255));
        assert_eq!(colors.indexed(196), rgb(255, 0, 0));
        assert_eq!(colors.indexed(232), rgb(8, 8, 8));
        assert_eq!(colors.indexed(255), rgb(238, 238, 238));
        assert_eq!(colors.get(257), colors.background);
        assert_eq!(colors.get(1), colors.ansi[1]);
    }
}
