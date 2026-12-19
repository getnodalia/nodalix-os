//! The terminal's colours are NDL's: each one is read from a hidden label whose CSS `color` is
//! a token, so a theme (light, dark, high contrast, an accent) reaches the terminal like any other
//! widget, and the app never names a colour of its own.

use ndl::gtk::{self, gdk, prelude::*};
use nodalia_gtk as ndl;

const NAMES: [&str; 11] = [
    "sw-fg",
    "sw-bg",
    "sw-raised",
    "sw-red",
    "sw-green",
    "sw-yellow",
    "sw-blue",
    "sw-cyan",
    "sw-accent",
    "sw-selection",
    "sw-fg",
];

/// The hidden labels. Add [`Swatches::widget`] anywhere in the window.
pub struct Swatches {
    holder: gtk::Box,
    labels: Vec<gtk::Label>,
}

/// What a terminal is painted with.
pub struct Palette {
    pub foreground: gdk::RGBA,
    pub background: gdk::RGBA,
    pub cursor: gdk::RGBA,
    pub selection: gdk::RGBA,
    pub ansi: [gdk::RGBA; 16],
}

impl Swatches {
    pub fn new() -> Self {
        let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
        holder.add_css_class("terminal-swatches");
        holder.set_can_target(false);
        holder.set_focusable(false);
        holder.set_size_request(1, 1);
        holder.set_overflow(gtk::Overflow::Hidden);
        let labels = NAMES
            .iter()
            .map(|name| {
                let label = gtk::Label::new(None);
                label.add_css_class(name);
                holder.append(&label);
                label
            })
            .collect();
        Self { holder, labels }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.holder
    }

    /// The palette of the theme showing now.
    pub fn read(&self) -> Palette {
        let c = |i: usize| self.labels[i].color();
        let (fg, bg, raised) = (c(0), c(1), c(2));
        let (red, green, yellow, blue, cyan, accent, selection) =
            (c(3), c(4), c(5), c(6), c(7), c(8), c(9));
        let magenta = mix(&red, &blue, 0.5);
        // "Black" and "white" are the dark and the light of the two surfaces' ends, so they keep
        // their meaning in both modes.
        let (dark, light) = if luma(&fg) < luma(&raised) {
            (fg, raised)
        } else {
            (raised, fg)
        };
        let normal = [dark, red, green, yellow, blue, magenta, cyan, light];
        // Bright is the same hue pushed toward the text colour: lighter on dark, darker on light.
        let toward = if luma(&bg) < 0.5 { c(10) } else { dark };
        let bright: Vec<gdk::RGBA> = normal.iter().map(|n| mix(n, &toward, 0.28)).collect();
        let mut ansi = [fg; 16];
        ansi[..8].copy_from_slice(&normal);
        ansi[8..].copy_from_slice(&bright);
        // Bright black must stay readable on the background: it is what shells use for hints.
        ansi[8] = mix(&bg, &c(10), 0.5);
        Palette {
            foreground: fg,
            background: bg,
            cursor: accent,
            selection,
            ansi,
        }
    }
}

impl Palette {
    pub fn apply(&self, terminal: &vte4::Terminal) {
        use vte4::{TerminalExt, TerminalExtManual};
        let refs: Vec<&gdk::RGBA> = self.ansi.iter().collect();
        terminal.set_colors(Some(&self.foreground), Some(&self.background), &refs);
        terminal.set_color_cursor(Some(&self.cursor));
        terminal.set_color_cursor_foreground(Some(&self.background));
        terminal.set_color_highlight(Some(&self.selection));
        terminal.set_color_highlight_foreground(Some(&self.foreground));
    }
}

fn luma(c: &gdk::RGBA) -> f32 {
    0.2126 * c.red() + 0.7152 * c.green() + 0.0722 * c.blue()
}

/// `a` moved `t` of the way toward `b`.
fn mix(a: &gdk::RGBA, b: &gdk::RGBA, t: f32) -> gdk::RGBA {
    let lerp = |x: f32, y: f32| x + (y - x) * t;
    gdk::RGBA::new(
        lerp(a.red(), b.red()),
        lerp(a.green(), b.green()),
        lerp(a.blue(), b.blue()),
        1.0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixing_is_linear() {
        let black = gdk::RGBA::new(0.0, 0.0, 0.0, 1.0);
        let white = gdk::RGBA::new(1.0, 1.0, 1.0, 1.0);
        assert_eq!(mix(&black, &white, 0.0), black);
        assert_eq!(mix(&black, &white, 1.0), white);
        assert!((mix(&black, &white, 0.5).red() - 0.5).abs() < 1e-6);
    }

    #[test]
    fn luma_orders_black_below_white() {
        let black = gdk::RGBA::new(0.0, 0.0, 0.0, 1.0);
        let white = gdk::RGBA::new(1.0, 1.0, 1.0, 1.0);
        assert!(luma(&black) < luma(&white));
    }
}
