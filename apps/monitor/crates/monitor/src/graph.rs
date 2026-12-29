//! A line graph with a filled area that fades towards the bottom.

use std::collections::VecDeque;

use nodalix_nui::ui::{epaint::Mesh, pos2, Color32, Pos2, Rect, Shape, Stroke, Ui};

use crate::sampler::HISTORY;

/// The fewest samples a graph spreads across its width: a graph that has just opened is not a
/// line in the corner of an empty box. Past this many the picture slowly zooms out, one sample
/// at a time, until it holds the whole history.
const MIN_SPAN: usize = 24;

/// X of sample `i` out of `n` shown, the newest at the right edge.
fn x_of(i: usize, n: usize, width: f32) -> f32 {
    let span = n.clamp(MIN_SPAN, HISTORY);
    let step = width / (span - 1) as f32;
    width - (n - 1 - i) as f32 * step
}

/// The greatest sample kept.
pub fn peak(data: &VecDeque<f64>) -> f64 {
    data.iter().copied().fold(0.0, f64::max)
}

/// Draws `data` in `rect` in `ink`; `max` is the value at the top. `guides` adds three faint
/// lines across.
pub fn paint(ui: &Ui, rect: Rect, data: &VecDeque<f64>, max: f64, ink: Color32, guides: bool) {
    let painter = ui.painter().with_clip_rect(rect.expand(1.0));
    if guides {
        for i in 1..4 {
            let y = (rect.top() + rect.height() * i as f32 / 4.0).round() + 0.5;
            painter.hline(
                rect.x_range(),
                y,
                Stroke::new(1.0, ink.gamma_multiply(0.10)),
            );
        }
    }
    let n = data.len();
    if n == 0 {
        return;
    }
    let max = max.max(f64::MIN_POSITIVE);
    let h = rect.height();
    let y_of = |v: f64| rect.top() + h - (v / max).clamp(0.0, 1.0) as f32 * (h - 2.0) - 1.0;
    let points: Vec<Pos2> = data
        .iter()
        .enumerate()
        .map(|(i, v)| pos2(rect.left() + x_of(i, n, rect.width()), y_of(*v)))
        .collect();
    // The fill fades towards the bottom, so the line reads first.
    let shade = |y: f32| {
        let down = ((y - rect.top()) / h).clamp(0.0, 1.0);
        ink.gamma_multiply(0.32 - 0.30 * down)
    };
    let mut mesh = Mesh::default();
    for (at, point) in points.iter().enumerate() {
        mesh.colored_vertex(*point, shade(point.y));
        mesh.colored_vertex(pos2(point.x, rect.bottom()), shade(rect.bottom()));
        if at > 0 {
            let v = (at as u32 - 1) * 2;
            mesh.add_triangle(v, v + 1, v + 2);
            mesh.add_triangle(v + 1, v + 3, v + 2);
        }
    }
    painter.add(Shape::mesh(mesh));
    let newest = points[n - 1];
    painter.add(Shape::line(points, Stroke::new(2.0, ink)));
    painter.circle_filled(
        pos2(
            (rect.right() - 3.0).max(rect.left()),
            newest.y.clamp(
                rect.top() + 3.0,
                (rect.bottom() - 3.0).max(rect.top() + 3.0),
            ),
        ),
        3.0,
        ink,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_sample_sits_at_the_right_edge() {
        assert_eq!(x_of(4, 5, 590.0), 590.0);
        assert!((x_of(3, 5, 590.0) - (590.0 - 590.0 / 23.0)).abs() < 1e-3);
    }

    #[test]
    fn a_full_history_spans_the_width() {
        assert!(x_of(0, HISTORY, 590.0).abs() < 1e-3);
    }

    #[test]
    fn a_new_graph_still_spreads_over_the_width() {
        // Five samples are the right fifth of a graph made for twenty-four.
        assert!((x_of(0, 5, 230.0) - (230.0 - 4.0 * 10.0)).abs() < 1e-3);
        // From twenty-four on, the oldest sample is at the left edge.
        assert!(x_of(0, MIN_SPAN, 230.0).abs() < 1e-3);
    }
}
