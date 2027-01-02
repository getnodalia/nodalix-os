// SPDX-License-Identifier: GPL-3.0-or-later
//! What the locked screen looks like: the time, who it is and the password.

use egui::{Align2, Color32, FontId, Rect, Ui, pos2, vec2};
use nodalia_theme::{Palette, for_egui::color};

/// What one picture of the lock says.
pub struct Picture<'a> {
    pub style: &'a nodalix_shell::spaces::Lock,
    pub details: &'a str,
    pub time: &'a str,
    pub day: &'a str,
    pub name: &'a str,
    pub length: usize,
    pub checking: bool,
    pub wrong: bool,
    pub caps: bool,
}

const FIELD: egui::Vec2 = vec2(300.0, 44.0);

/// What is laid over the desktop's picture, which the engine draws blurred behind the lock:
/// enough of it for the words to be read over any picture.
fn veil(palette: &Palette) -> Color32 {
    color(palette.surface_window).gamma_multiply(0.67)
}

pub fn draw(ui: &mut Ui, palette: &Palette, picture: &Picture) {
    let whole = ui.max_rect();
    let painter = ui.painter();
    if nodalix_shell::theme::blur_enabled() {
        // Keep a high-contrast column under the clock and login card.
        // The sides reveal more of the blurred wallpaper, never windows.
        let center = whole.center().x;
        let half = (whole.width() * 0.5).min(264.);
        let middle = veil(palette);
        let edge = middle.gamma_multiply(0.48);
        let mut wash = egui::Mesh::default();
        for (x, shade) in [
            (whole.left(), edge),
            (center - half, middle),
            (center + half, middle),
            (whole.right(), edge),
        ] {
            wash.colored_vertex(pos2(x, whole.top()), shade);
            wash.colored_vertex(pos2(x, whole.bottom()), shade);
        }
        for i in [0, 2, 4] {
            wash.add_triangle(i, i + 1, i + 2);
            wash.add_triangle(i + 1, i + 3, i + 2);
        }
        painter.add(wash);
    } else {
        painter.rect_filled(whole, 0.0, color(palette.surface_window));
    }
    let style = picture.style;
    let ink = color(palette.text_primary);
    let accent = color(palette.accent_default);
    let line = |y: f32, text: &str, points: f32, chip: bool| {
        let mut job = egui::text::LayoutJob::simple_singleline(
            text.to_owned(),
            FontId::proportional(points),
            ink,
        );
        job.wrap =
            egui::text::TextWrapping::truncate_at_width((whole.width() - 64.).clamp(1., 490.));
        let layout = painter.layout_job(job);
        let at = pos2(whole.center().x, y);
        if chip {
            let pill = Rect::from_center_size(at, layout.size() + vec2(34., 18.));
            painter.add(nodalix_shell::theme::material(
                ui.ctx(),
                pill,
                18,
                palette.surface_panel,
                nodalix_shell::theme::Finish::Widget,
                1.,
            ));
        }
        painter.galley(at - layout.size() * 0.5, layout, ink);
    };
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
    let top = whole.top() + height * 0.18;
    let max_size = if style.compact { 66. } else { 122. };
    let size = (height * 0.135)
        .min(whole.width() * 0.26)
        .clamp(36.0, max_size);
    if height >= 420.0 {
        words(top, picture.time, size, palette.text_primary);
        let date_y = top + size * 0.72 + 6.;
        line(date_y, picture.day, 17., false);
        if !picture.details.is_empty() && height >= 530. {
            line(date_y + 45., picture.details, 14., true);
        }
        if !style.message.trim().is_empty() && height >= 510. {
            line(whole.bottom() - 34., &style.message, 14., false);
        }
    }
    let middle = whole.top() + (height * 0.69).min(height - 86.0);
    let width = (whole.width() - 32.0).clamp(90.0, 352.0);
    let card = Rect::from_center_size(pos2(centre, middle - 20.0), vec2(width, 184.0));
    painter.add(nodalix_shell::theme::card(ui.ctx(), card, palette));
    let avatar = pos2(centre, middle - 94.);
    painter.circle_filled(avatar, 41., accent.gamma_multiply(0.13));
    painter.circle_filled(avatar, 36.0, color(palette.accent_default));
    let initial: String = picture
        .name
        .chars()
        .take(1)
        .flat_map(char::to_uppercase)
        .collect();
    if style.hide_name {
        let white = color(palette.text_on_accent);
        painter.circle_stroke(avatar - vec2(0., 6.), 8., egui::Stroke::new(2.5, white));
        painter.rect_filled(
            Rect::from_center_size(avatar + vec2(0., 5.), vec2(24., 18.)),
            5.,
            white,
        );
        painter.circle_filled(avatar + vec2(0., 5.), 2.4, accent);
    } else {
        words(middle - 94.0, &initial, 32.0, palette.text_on_accent);
    }
    let mut name = egui::text::LayoutJob::simple_singleline(
        if style.hide_name {
            "Nodalix".into()
        } else {
            picture.name.into()
        },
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
    nodalix_shell::theme::password_field(ui, field, palette, picture.wrong);
    if picture.length == 0 || picture.checking {
        let says = if picture.checking {
            "Comprobando…"
        } else {
            "Contraseña"
        };
        words(field.center().y, says, 15.0, palette.text_tertiary);
    } else {
        nodalix_shell::theme::password_dots(ui, field, palette, picture.length, true);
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
