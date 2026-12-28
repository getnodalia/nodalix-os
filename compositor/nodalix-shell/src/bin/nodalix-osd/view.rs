// SPDX-License-Identifier: GPL-3.0-or-later
//! The pill that says how loud or how bright it now is.

use egui::{Rect, Stroke, StrokeKind, Ui, pos2, vec2};
use nodalia_theme::{Palette, for_egui::color};
use nodalix_shell::signs;

pub const WIDTH: u32 = 280;
pub const HEIGHT: u32 = 52;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    Sound { muted: bool },
    Microphone { muted: bool },
    Light,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub sign: Sign,
    /// From 0 to 1.
    pub level: f32,
}

pub fn draw(ui: &mut Ui, palette: &Palette, shown: Shown) {
    let card = ui.max_rect();
    ui.painter().rect(
        card,
        card.height() / 2.0,
        color(palette.surface_panel),
        Stroke::new(1.0, color(palette.border_default)),
        StrokeKind::Inside,
    );
    let sign = Rect::from_min_size(card.min + vec2(14.0, 8.0), vec2(36.0, 36.0));
    let percent = signs::percent(shown.level);
    let symbol = match shown.sign {
        Sign::Sound { muted } => signs::speaker(percent, muted),
        Sign::Microphone { muted } => signs::microphone(percent, muted),
        Sign::Light => signs::BRIGHTNESS,
    };
    symbol.paint(ui, sign, palette.text_primary);
    let track = Rect::from_min_max(
        pos2(sign.right() + 12.0, card.center().y - 3.0),
        pos2(card.right() - 24.0, card.center().y + 3.0),
    );
    ui.painter()
        .rect_filled(track, 3.0, color(palette.control_track));
    let silent = matches!(
        shown.sign,
        Sign::Sound { muted: true } | Sign::Microphone { muted: true }
    );
    let level = if silent {
        0.0
    } else {
        shown.level.clamp(0.0, 1.0)
    };
    let filled = track.left() + track.width() * level;
    ui.painter().rect_filled(
        Rect::from_min_max(track.min, pos2(filled, track.bottom())),
        3.0,
        color(palette.accent_default),
    );
}
