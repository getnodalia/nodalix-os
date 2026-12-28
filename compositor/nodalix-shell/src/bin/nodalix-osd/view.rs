// SPDX-License-Identifier: GPL-3.0-or-later
//! The pill that says how loud or how bright it now is.

use egui::{Rect, Stroke, StrokeKind, Ui, pos2, vec2};
use nodalia_theme::{Palette, for_egui::color, slider::Capsule};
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
        nodalix_shell::theme::glass(palette.surface_panel, 0.75),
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
    let silent = matches!(
        shown.sign,
        Sign::Sound { muted: true } | Sign::Microphone { muted: true }
    );
    let level = if silent {
        0.0
    } else {
        shown.level.clamp(0.0, 1.0)
    };
    // A read-only view of the same control. Never consume a click or take focus.
    const HEIGHT: f32 = 22.0;
    let track = Rect::from_min_max(
        pos2(sign.right() + 8.0, card.center().y - HEIGHT / 2.0),
        pos2(card.right() - 16.0, card.center().y + HEIGHT / 2.0),
    );
    let response = ui.interact(track, ui.scope_id().with("level"), egui::Sense::hover());
    let travel = track.shrink2(vec2(Capsule::overhang(HEIGHT), 0.0));
    Capsule::new(travel, level)
        .height(HEIGHT)
        .paint(ui, &response);
}
