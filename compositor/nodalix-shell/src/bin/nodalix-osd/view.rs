// SPDX-License-Identifier: GPL-3.0-or-later
//! The pill that says how loud or how bright it now is.

use egui::{Rect, Stroke, StrokeKind, Ui, pos2, vec2};
use nodalia_theme::{Palette, for_egui::color};
use nodalix_shell::signs::{speaker, sun};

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
    match shown.sign {
        Sign::Sound { muted } => speaker(ui, palette, sign, muted),
        Sign::Microphone { muted } => microphone(ui, palette, sign, muted),
        Sign::Light => sun(ui, palette, sign),
    }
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

fn microphone(ui: &Ui, palette: &Palette, area: Rect, muted: bool) {
    let ink = color(palette.text_primary);
    let line = Stroke::new(1.5, ink);
    let centre = area.center();
    let at = |x: f32, y: f32| centre + vec2(x, y);
    ui.painter()
        .rect_filled(Rect::from_min_max(at(-3.0, -9.0), at(3.0, 2.0)), 3.0, ink);
    let cup: Vec<_> = (0..=12)
        .map(|step| {
            let angle = step as f32 / 12.0 * std::f32::consts::PI;
            at(angle.cos() * 6.0, -1.0 + angle.sin() * 6.0)
        })
        .collect();
    ui.painter().add(egui::Shape::line(cup, line));
    ui.painter()
        .line_segment([at(0.0, 5.0), at(0.0, 9.0)], line);
    if muted {
        ui.painter()
            .line_segment([at(-8.0, -8.0), at(8.0, 8.0)], line);
    }
}
