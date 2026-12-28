// SPDX-License-Identifier: GPL-3.0-or-later
//! The pill that says how loud or how bright it now is.

use egui::{Rect, Ui, pos2, vec2};
use nodalia_theme::{Palette, slider::Capsule};
use nodalix_shell::signs;

pub const WIDTH: u32 = 280;
pub const HEIGHT: u32 = 52;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    Sound { muted: bool },
    Microphone { muted: bool },
    Light,
    Keyboard,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub sign: Sign,
    /// From 0 to 1.
    pub level: f32,
}

pub fn draw(ui: &mut Ui, palette: &Palette, shown: Shown) {
    let card = ui.max_rect();
    ui.painter().add(nodalix_shell::theme::material(
        ui.ctx(),
        card,
        (card.height() / 2.0) as u8,
        palette.surface_panel,
        nodalix_shell::theme::Finish::Panel,
        1.0,
    ));
    let sign = Rect::from_min_size(card.min + vec2(14.0, 8.0), vec2(36.0, 36.0));
    let percent = signs::percent(shown.level);
    let ink = palette.text_primary;
    match shown.sign {
        Sign::Sound { muted } => signs::speaker(percent, muted).paint(ui, sign, ink),
        Sign::Microphone { muted } => signs::microphone(percent, muted).paint(ui, sign, ink),
        Sign::Light => signs::BRIGHTNESS.paint(ui, sign, ink),
        Sign::Keyboard => signs::keyboard(ui, sign, ink),
    }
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
