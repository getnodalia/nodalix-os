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

/// Waves over a point, as many lit as the signal is strong.
pub fn wifi(ui: &Ui, palette: &Palette, area: Rect, strength: u8) {
    let base = area.center() + vec2(0.0, 6.0);
    let lit = match strength {
        0..=33 => 1,
        34..=66 => 2,
        _ => 3,
    };
    for wave in 1..=3 {
        let ink = if wave <= lit {
            color(palette.text_primary)
        } else {
            color(palette.text_tertiary)
        };
        let radius = 4.0 * wave as f32;
        let points = (0..=12)
            .map(|step| {
                // A quarter of a circle over the point.
                let angle = (225.0 + 7.5 * step as f32).to_radians();
                base + vec2(angle.cos(), angle.sin()) * radius
            })
            .collect();
        ui.painter()
            .add(egui::Shape::line(points, Stroke::new(1.5, ink)));
    }
    ui.painter()
        .circle_filled(base, 1.5, color(palette.text_primary));
}

/// A network by cable: two computers joined below one.
pub fn wired(ui: &Ui, palette: &Palette, area: Rect) {
    let line = Stroke::new(1.5, color(palette.text_primary));
    let centre = area.center();
    let at = |x: f32, y: f32| centre + vec2(x, y);
    for [from, to] in [
        [at(0.0, -2.0), at(0.0, 2.0)],
        [at(-5.0, 2.0), at(5.0, 2.0)],
        [at(-5.0, 2.0), at(-5.0, 4.0)],
        [at(5.0, 2.0), at(5.0, 4.0)],
    ] {
        ui.painter().line_segment([from, to], line);
    }
    for middle in [at(0.0, -4.5), at(-5.0, 6.0), at(5.0, 6.0)] {
        ui.painter().rect_filled(
            Rect::from_center_size(middle, vec2(5.0, 4.0)),
            1.0,
            color(palette.text_primary),
        );
    }
}

/// No network: an empty ring struck through.
pub fn offline(ui: &Ui, palette: &Palette, area: Rect) {
    let line = Stroke::new(1.5, color(palette.text_secondary));
    let centre = area.center();
    ui.painter().circle_stroke(centre, 6.0, line);
    ui.painter()
        .line_segment([centre + vec2(-4.5, 4.5), centre + vec2(4.5, -4.5)], line);
}

/// Bluetooth's rune.
pub fn bluetooth(ui: &Ui, palette: &Palette, area: Rect) {
    let centre = area.center();
    let at = |x: f32, y: f32| centre + vec2(x, y);
    let points = vec![
        at(-4.0, -3.5),
        at(4.0, 3.5),
        at(0.0, 7.0),
        at(0.0, -7.0),
        at(4.0, -3.5),
        at(-4.0, 3.5),
    ];
    ui.painter().add(egui::Shape::line(
        points,
        Stroke::new(1.4, color(palette.text_primary)),
    ));
}

/// A crescent, for do not disturb.
pub fn moon(ui: &Ui, palette: &Palette, area: Rect) {
    let centre = area.center() + vec2(-0.5, 0.5);
    // What a circle leaves uncovered when another of the same size sits up and to the right.
    let (radius, bite) = (6.5_f32, vec2(3.8, -3.0));
    let turned = bite.angle();
    let half = (bite.length() / (2.0 * radius)).clamp(-1.0, 1.0).acos();
    let arc = |from: f32, to: f32, around: egui::Vec2| {
        (0..=20).map(move |step| {
            let angle = from + (to - from) * step as f32 / 20.0;
            centre + around + vec2(angle.cos(), angle.sin()) * radius
        })
    };
    let back = turned + std::f32::consts::PI;
    let outer = arc(
        turned + half,
        turned + std::f32::consts::TAU - half,
        egui::Vec2::ZERO,
    );
    // Home again along the biting circle. Two lines, as one would shoot out at its points.
    let inner = arc(back + half, back - half, bite);
    let line = Stroke::new(1.5, color(palette.text_primary));
    ui.painter().add(egui::Shape::line(outer.collect(), line));
    ui.painter().add(egui::Shape::line(inner.collect(), line));
}

/// A battery filled as far as it is charged.
pub fn battery(ui: &Ui, palette: &Palette, area: Rect, percent: u8, charging: bool) {
    let ink = color(palette.text_primary);
    let body = Rect::from_center_size(area.center() - vec2(1.0, 0.0), vec2(18.0, 10.0));
    ui.painter()
        .rect_stroke(body, 3.0, Stroke::new(1.2, ink), egui::StrokeKind::Inside);
    ui.painter().rect_filled(
        Rect::from_center_size(body.right_center() + vec2(1.5, 0.0), vec2(2.0, 4.0)),
        1.0,
        ink,
    );
    let fill = body.shrink(2.5);
    let fill = Rect::from_min_size(
        fill.min,
        vec2(
            fill.width() * f32::from(percent.min(100)) / 100.0,
            fill.height(),
        ),
    );
    let low = percent <= 15 && !charging;
    ui.painter().rect_filled(
        fill,
        1.0,
        if low {
            color(palette.status_danger_fg)
        } else if charging {
            color(palette.status_success_fg)
        } else {
            ink
        },
    );
}
