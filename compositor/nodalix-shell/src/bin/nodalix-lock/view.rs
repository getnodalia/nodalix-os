// SPDX-License-Identifier: GPL-3.0-or-later
//! What the locked screen looks like: the time, who it is and the password.

use egui::{Align2, Color32, FontId, Rect, Stroke, StrokeKind, Ui, pos2, vec2};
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

/// What is laid over the desktop's picture, which the engine draws blurred behind the lock:
/// enough of it for the words to be read over any picture.
fn veil(palette: &Palette) -> Color32 {
    color(palette.surface_window).gamma_multiply(0.75)
}

pub fn draw(ui: &mut Ui, palette: &Palette, picture: &Picture) {
    let whole = ui.max_rect();
    let painter = ui.painter();
    painter.rect_filled(whole, 0.0, veil(palette));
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
    let height = whole.height();
    let top = whole.top() + height * 0.19;
    let size = (height * 0.14).clamp(42.0, 116.0);
    if height >= 420.0 {
        words(top, picture.time, size, palette.text_primary);
        words(top + size * 0.73, picture.day, 17.0, palette.text_primary);
    }
    let middle = whole.top() + (height * 0.68).min(height - 82.0);
    let width = (whole.width() - 32.0).clamp(90.0, 352.0);
    let card = Rect::from_center_size(pos2(centre, middle - 20.0), vec2(width, 184.0));
    painter.add(nodalix_shell::theme::card(card, palette));
    painter.circle_filled(
        pos2(centre, middle - 94.0),
        40.0,
        color(palette.surface_panel),
    );
    painter.circle_filled(
        pos2(centre, middle - 94.0),
        36.0,
        color(palette.accent_default),
    );
    let initial: String = picture
        .name
        .chars()
        .take(1)
        .flat_map(char::to_uppercase)
        .collect();
    words(middle - 94.0, &initial, 32.0, palette.text_on_accent);
    let mut name = egui::text::LayoutJob::simple_singleline(
        picture.name.into(),
        FontId::proportional(18.0),
        color(palette.text_primary),
    );
    name.wrap = egui::text::TextWrapping::truncate_at_width(width - 32.0);
    let label = painter.layout_job(name);
    painter.galley(
        pos2(
            centre - label.size().x / 2.0,
            middle - 36.0 - label.size().y / 2.0,
        ),
        label,
        color(palette.text_primary),
    );

    let field = Rect::from_center_size(
        pos2(centre, middle + 8.0),
        vec2(FIELD.x.min(width - 36.0), FIELD.y),
    );
    let edge = if picture.wrong {
        palette.status_danger_fg
    } else {
        palette.accent_default
    };
    painter.rect(
        field,
        12.0,
        color(palette.control_bg),
        Stroke::new(1.0, color(edge)),
        StrokeKind::Inside,
    );
    if picture.length == 0 || picture.checking {
        let says = if picture.checking {
            "Comprobando…"
        } else {
            "Contraseña"
        };
        words(field.center().y, says, 15.0, palette.text_tertiary);
    } else {
        // As many dots as fit; a longer password just fills the field.
        let shown = picture
            .length
            .min(((field.width() / DOT) as usize).saturating_sub(2));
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
        words(below, "Contraseña incorrecta", 14.0, palette.text_primary);
    } else if picture.caps {
        words(below, "Bloq Mayús activado", 14.0, palette.text_primary);
    } else if !picture.checking {
        words(
            below,
            "Pulsa Intro para desbloquear",
            13.0,
            palette.text_secondary,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodalia_theme::{Accent, Mode};

    /// How light a colour looks, as WCAG counts it.
    fn light(red: f32, green: f32, blue: f32) -> f32 {
        let linear = |part: f32| {
            let part = part / 255.0;
            if part <= 0.04045 {
                part / 12.92
            } else {
                ((part + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue)
    }

    fn contrast(ink: Color32, veil: Color32, behind: f32) -> f32 {
        // Premultiplied: what is behind shows by what the veil leaves.
        let left = 1.0 - f32::from(veil.a()) / 255.0;
        let under = light(
            f32::from(veil.r()) + behind * left,
            f32::from(veil.g()) + behind * left,
            f32::from(veil.b()) + behind * left,
        );
        let ink = light(f32::from(ink.r()), f32::from(ink.g()), f32::from(ink.b()));
        (ink.max(under) + 0.05) / (ink.min(under) + 0.05)
    }

    #[test]
    fn the_picture_shows_through_and_the_words_can_still_be_read() {
        for mode in [Mode::Light, Mode::Dark] {
            let palette = mode.palette_with(Accent::Nodalix);
            let veil = veil(&palette);
            assert!(veil.a() < 220, "nothing would show through");
            for behind in [0.0, 255.0] {
                // Every word that lies on the veil is written in this ink.
                let found = contrast(color(palette.text_primary), veil, behind);
                assert!(found >= 4.5, "{mode:?} over {behind}: {found}");
            }
        }
    }
}
