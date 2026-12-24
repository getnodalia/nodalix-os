// SPDX-License-Identifier: GPL-3.0-or-later
//! What the locked screen looks like: the time, who it is and the password.

use egui::{Align2, FontId, Rect, Stroke, StrokeKind, Ui, pos2, vec2};
use nodalia_theme::{Palette, for_egui::color};

/// What one picture of the lock says.
pub struct Picture<'a> {
    pub time: &'a str,
    pub day: &'a str,
    pub name: &'a str,
    pub length: usize,
    pub checking: bool,
    pub wrong: bool,
    pub caps: bool,
}

const FIELD: egui::Vec2 = vec2(300.0, 44.0);
const DOT: f32 = 12.0;

pub fn draw(ui: &mut Ui, palette: &Palette, picture: &Picture) {
    let whole = ui.max_rect();
    let painter = ui.painter();
    painter.rect_filled(whole, 0.0, color(palette.surface_window));
    let centre = whole.center().x;
    let words = |y: f32, says: &str, size: f32, ink| {
        painter.text(
            pos2(centre, y),
            Align2::CENTER_CENTER,
            says,
            FontId::proportional(size),
            color(ink),
        );
    };
    let top = whole.top() + whole.height() * 0.22;
    words(top, picture.time, 88.0, palette.text_primary);
    words(top + 68.0, picture.day, 18.0, palette.text_secondary);

    let middle = whole.top() + whole.height() * 0.58;
    painter.circle_filled(
        pos2(centre, middle - 92.0),
        36.0,
        color(palette.accent_default),
    );
    let initial: String = picture
        .name
        .chars()
        .take(1)
        .flat_map(char::to_uppercase)
        .collect();
    words(middle - 92.0, &initial, 32.0, palette.text_on_accent);
    words(middle - 36.0, picture.name, 18.0, palette.text_primary);

    let field = Rect::from_center_size(pos2(centre, middle + 8.0), FIELD);
    let edge = if picture.wrong {
        palette.status_danger_fg
    } else {
        palette.border_strong
    };
    painter.rect(
        field,
        12.0,
        color(palette.control_bg),
        Stroke::new(1.0, color(edge)),
        StrokeKind::Inside,
    );
    if picture.length == 0 {
        let says = if picture.checking {
            "Comprobando…"
        } else {
            "Contraseña"
        };
        words(field.center().y, says, 15.0, palette.text_tertiary);
    } else {
        // As many dots as fit; a longer password just fills the field.
        let shown = picture.length.min((FIELD.x / DOT) as usize - 2);
        let left = field.center().x - (shown as f32 - 1.0) * DOT / 2.0;
        for place in 0..shown {
            painter.circle_filled(
                pos2(left + place as f32 * DOT, field.center().y),
                3.5,
                color(palette.text_primary),
            );
        }
    }
    let below = field.bottom() + 24.0;
    if picture.wrong {
        words(
            below,
            "Contraseña incorrecta",
            14.0,
            palette.status_danger_fg,
        );
    } else if picture.caps {
        words(below, "Bloq Mayús activado", 14.0, palette.text_secondary);
    }
}
