// SPDX-License-Identifier: GPL-3.0-or-later
//! Progress rail for full-screen setup. Only the progress indicator animates.
use crate::{
    theme::Look,
    ui::{self, vec2, Align2, Color32, Mesh, Painter, Rect, Stroke, Ui},
};

fn backdrop(p: &Painter, rect: Rect, high_contrast: bool) {
    let navy = Color32::from_rgb(12, 24, 53);
    if high_contrast {
        p.rect_filled(rect, 0, navy);
        return;
    }
    let mut mesh = Mesh::default();
    for (point, color) in [
        (rect.left_top(), Color32::from_rgb(26, 55, 110)),
        (rect.right_top(), navy),
        (rect.left_bottom(), Color32::from_rgb(13, 39, 93)),
        (rect.right_bottom(), Color32::from_rgb(8, 83, 106)),
    ] {
        mesh.colored_vertex(point, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 2, 3);
    p.add(ui::Shape::mesh(mesh));

    // Two overlapping, tapered folds of the Nodalix mark. Single meshes, no textures.
    for (delta, tint) in [
        (0.0, Color32::from_rgb(60, 129, 255)),
        (0.09, Color32::from_rgb(65, 218, 228)),
    ] {
        let mut mesh = Mesh::default();
        for n in 0..=48 {
            let t = n as f32 / 48.0;
            let crest = if delta == 0.0 { t } else { 1.0 - t };
            let y = 0.82 + delta - 0.18 * crest + 0.14 * (3.7 * crest).sin();
            let point = rect.min + vec2(rect.width() * t, rect.height() * y);
            for (depth, opacity) in [(0.0, 0.68), (1.6, 0.32), (rect.height() * 0.22, 0.0)] {
                mesh.colored_vertex(
                    point + vec2(0., depth),
                    tint.gamma_multiply(opacity * (0.25 + crest * 0.75)),
                );
            }
            if n > 0 {
                for i in [3 * n - 3, 3 * n - 2] {
                    mesh.add_triangle(i, i + 1, i + 3);
                    mesh.add_triangle(i + 1, i + 3, i + 4);
                }
            }
        }
        p.add(ui::Shape::mesh(mesh));
    }
}

// Small-size variant of the three strokes in nodalix-readme-logo.svg.
fn mark(p: &Painter, box_: Rect) {
    let a = box_.min;
    let u = box_.width() / 32.0;
    for (points, c) in [
        (
            &[
                (3., 17.),
                (7., 16.),
                (11., 20.),
                (11., 29.),
                (9., 29.),
                (3., 25.),
            ][..],
            Color32::from_rgb(156, 196, 255),
        ),
        (
            &[
                (21., 3.),
                (23., 3.),
                (29., 7.),
                (29., 17.),
                (26., 17.),
                (21., 12.),
            ][..],
            Color32::from_rgb(53, 211, 228),
        ),
        (
            &[
                (3., 14.),
                (3., 6.),
                (5., 3.),
                (9., 3.),
                (29., 23.),
                (29., 26.),
                (27., 29.),
                (23., 29.),
                (7., 13.),
            ][..],
            Color32::WHITE,
        ),
    ] {
        p.add(ui::Shape::convex_polygon(
            points
                .iter()
                .map(|&(x, y)| a + vec2(x * u, y * u))
                .collect(),
            c,
            Stroke::NONE,
        ));
    }
}

/// The content area left after the rail, or the whole output on compact screens.
pub fn rail(ui: &Ui, look: &Look, steps: &[&str], stage: usize) -> Rect {
    let mut rect = ui.ctx().content_rect();
    let base = look.color(look.palette.surface_window);
    if look.system.high_contrast {
        ui.painter().rect_filled(rect, 0, base);
    } else {
        // Extend the light on the rail into the page without blurring the form.
        let accent = look.color(look.palette.accent_default);
        let panel = look.color(look.palette.surface_panel);
        let mut face = Mesh::default();
        for (point, tint) in [
            (rect.left_top(), base.lerp_to_gamma(panel, 0.35)),
            (rect.right_top(), base.lerp_to_gamma(panel, 0.62)),
            (rect.left_bottom(), base.lerp_to_gamma(accent, 0.09)),
            (rect.right_bottom(), base),
        ] {
            face.colored_vertex(point, tint);
        }
        face.add_triangle(0, 1, 2);
        face.add_triangle(1, 2, 3);
        ui.painter().add(ui::Shape::mesh(face));
    }
    let scale = look.system.text_scale.max(1.0);
    if rect.width() < 960. * scale || rect.height() < 610. * scale || steps.is_empty() {
        return rect;
    }
    let width = (rect.width() * 0.29).clamp(282. * scale, 460. * scale);
    let left = Rect::from_min_size(rect.min, vec2(width, rect.height()));
    rect.min.x += width;
    let p = ui.painter().with_clip_rect(left);
    backdrop(&p, left, look.system.high_contrast);
    let white = Color32::WHITE;
    let ice = Color32::from_rgb(114, 231, 236);
    let dim = if look.system.high_contrast {
        white
    } else {
        Color32::from_rgb(194, 212, 239)
    };
    let start = left.min + vec2(width * 0.16, (left.height() * 0.108).min(132. * scale));
    let gap = (left.height() * 0.089).min(88. * scale);
    mark(&p, Rect::from_center_size(start, vec2(38., 38.) * scale));
    p.text(
        start + vec2(32., 0.) * scale,
        Align2::LEFT_CENTER,
        "Nodalix",
        look.strong(28.),
        white,
    );
    let first = start + vec2(0., gap * 1.65);
    let duration = if look.system.reduced_motion {
        0.0
    } else {
        0.21
    };
    let position = ui.ctx().animate_value_with_time(
        ui.scope_id().with("setup progress"),
        stage.min(steps.len() - 1) as f32,
        duration,
    );
    for (i, label) in steps.iter().enumerate() {
        let point = first + vec2(0., gap * i as f32);
        if i + 1 < steps.len() {
            let from = point + vec2(0., 21. * scale);
            let to = point + vec2(0., gap - 21. * scale);
            p.line_segment([from, to], Stroke::new(1.4, dim.gamma_multiply(0.35)));
            p.line_segment(
                [
                    from,
                    from + (to - from) * (position - i as f32).clamp(0., 1.),
                ],
                Stroke::new(1.6, ice),
            );
        }
        let current = stage == i;
        let done = stage > i;
        let radius = 15. * scale;
        if current {
            p.circle_filled(point, radius + 6. * scale, ice.gamma_multiply(0.13));
            p.circle_filled(point, radius, ice);
        } else {
            p.circle_stroke(
                point,
                radius,
                Stroke::new(1.5, if done { ice } else { dim.gamma_multiply(0.58) }),
            );
        }
        if done {
            p.line(
                vec![
                    point + vec2(-6., 0.) * scale,
                    point + vec2(-2., 4.) * scale,
                    point + vec2(6., -5.) * scale,
                ],
                Stroke::new(2. * scale, ice),
            );
        } else {
            p.text(
                point,
                Align2::CENTER_CENTER,
                (i + 1).to_string(),
                look.strong(14.),
                if current {
                    Color32::from_rgb(10, 36, 64)
                } else {
                    dim
                },
            );
        }
        p.text(
            point + vec2(32., 0.) * scale,
            Align2::LEFT_CENTER,
            label,
            if current {
                look.strong(18.)
            } else {
                look.medium(16.)
            },
            if current || done { white } else { dim },
        );
    }
    rect
}
