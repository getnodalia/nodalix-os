// SPDX-License-Identifier: GPL-3.0-or-later
//! The small drawings that more than one part of the shell uses.

use egui::{Rect, Stroke, Ui, vec2};
use nodalia_theme::{Palette, for_egui::color};

/// A loudspeaker, with waves or crossed out.
pub fn speaker(ui: &Ui, palette: &Palette, area: Rect, muted: bool) {
    let ink = color(palette.text_primary);
    let centre = area.center();
    let at = |x: f32, y: f32| centre + vec2(x, y);
    ui.painter().add(egui::Shape::convex_polygon(
        vec![
            at(-8.0, -3.0),
            at(-4.0, -3.0),
            at(1.0, -7.0),
            at(1.0, 7.0),
            at(-4.0, 3.0),
            at(-8.0, 3.0),
        ],
        ink,
        Stroke::NONE,
    ));
    let line = Stroke::new(1.5, ink);
    if muted {
        ui.painter()
            .line_segment([at(4.0, -3.0), at(9.0, 3.0)], line);
        ui.painter()
            .line_segment([at(4.0, 3.0), at(9.0, -3.0)], line);
    } else {
        ui.painter()
            .line_segment([at(5.0, -3.0), at(5.0, 3.0)], line);
        ui.painter()
            .line_segment([at(8.0, -6.0), at(8.0, 6.0)], line);
    }
}

/// A sun, for the screen's light.
pub fn sun(ui: &Ui, palette: &Palette, area: Rect) {
    let ink = color(palette.text_primary);
    let centre = area.center();
    ui.painter().circle_filled(centre, 4.0, ink);
    for ray in 0..8 {
        let angle = ray as f32 * std::f32::consts::FRAC_PI_4;
        let way = vec2(angle.cos(), angle.sin());
        ui.painter().line_segment(
            [centre + way * 6.5, centre + way * 9.0],
            Stroke::new(1.5, ink),
        );
    }
}
