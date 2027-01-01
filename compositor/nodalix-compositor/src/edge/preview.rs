// SPDX-License-Identifier: GPL-3.0-or-later
//! A miniature of the proposed desktop. Only geometry reaches the painter:
//! no client buffers, window titles, icons or extra screen textures.

use nodalia_theme::{Mode, Rgba};

use super::Preview;
use crate::geometry::Area;

fn rect(x: i32, y: i32, width: i32, height: i32) -> Area {
    Area {
        x,
        y,
        width,
        height,
    }
}

/// Clip in desktop coordinates before projecting. Round shared edges, not
/// widths, and separate adjoining silhouettes even at thumbnail scale.
fn project(window: Area, usable: Area, map: Area) -> Option<Area> {
    let axis = |at, size, origin, span, start, length| {
        let span = i64::from(span);
        let offset = i64::from(at) - i64::from(origin);
        let low = offset.max(0);
        let high = (offset + i64::from(size)).min(span);
        if high <= low {
            return None;
        }
        let pixel = |v| ((v * i64::from(length) + span / 2) / span) as i32;
        let from = pixel(low).min(length - 1);
        let width = (pixel(high) - from).max(1);
        let inset = i32::from(width >= 6);
        Some((start + from + inset, width - inset * 2))
    };
    let (x, w) = axis(
        window.x,
        window.width,
        usable.x,
        usable.width,
        map.x,
        map.width,
    )?;
    let (y, h) = axis(
        window.y,
        window.height,
        usable.y,
        usable.height,
        map.y,
        map.height,
    )?;
    Some(rect(x, y, w, h))
}

/// Emit front to back in global logical pixels. Reveal translates the whole
/// card, so the renderer can reuse its pictures throughout the gesture.
pub(super) fn paint(
    preview: &Preview<'_>,
    usable: Area,
    accent: Rgba,
    mut draw: impl FnMut(Area, i32, Rgba, f64, Option<&str>),
) {
    let alpha = preview.reveal.clamp(0., 1.);
    if !alpha.is_finite() || alpha <= 0. || usable.width < 180 || usable.height < 120 {
        return;
    }
    let (Some(right), Some(_)) = (
        usable.x.checked_add(usable.width),
        usable.y.checked_add(usable.height),
    ) else {
        return;
    };
    let palette = Mode::Dark.palette();
    let white = palette.text_primary;
    let compact = usable.width < 240 || usable.height < 160;
    let head = if compact { 28 } else { 34 } + if preview.overflow { 17 } else { 0 };
    let foot = if compact { 36 } else { 42 };
    let width = (usable.width / 6).clamp(166, 218).min(usable.width - 72);
    let room = width - 24;
    let aspect = f64::from(usable.width) / f64::from(usable.height);
    let height_limit = (usable.height - head - foot - 16).min(130);
    let h = ((f64::from(room) / aspect).round() as i32).clamp(23, height_limit);
    let w = ((f64::from(h) * aspect).round() as i32).clamp(34, room);
    let height = head + h + foot;
    // Leave the active edge and the pointer clear, even during entry.
    let gutter = 44 + (alpha * 16.).round() as i32;
    let x = if preview.right {
        right - gutter - width
    } else {
        usable.x + gutter
    };
    let y = usable.y + (usable.height - height) / 2;
    let stage = rect(x + (width - w) / 2, y + head, w, h);
    let map = rect(stage.x + 3, stage.y + 3, w - 6, h - 6);
    let mut item = |area: Area, radius: i32, color, opacity: f64, label: Option<&str>| {
        let radius = radius.min(area.width.min(area.height) / 2);
        draw(area, radius, color, alpha * opacity, label);
    };

    let title = format!("Escritorio {}", preview.number);
    let label = |top| rect(x + 6, top, width - 12, 18);
    item(
        label(y + if compact { 5 } else { 8 }),
        0,
        white,
        1.,
        Some(&title),
    );
    if preview.overflow {
        let text = if compact {
            "No cabe al lado"
        } else {
            "No cabe en el contiguo"
        };
        item(
            label(stage.y - 22),
            0,
            palette.text_secondary,
            1.,
            Some(text),
        );
    }
    let action = match (preview.ready, compact) {
        (true, false) => "Suelta para mover",
        (false, false) => "Mantén en el borde",
        (true, true) => "Suelta",
        (false, true) => "Mantén",
    };
    let bottom = stage.y + h;
    item(
        label(bottom + foot - 25),
        0,
        if preview.ready { accent } else { white },
        1.,
        Some(action),
    );
    let track = rect(x + 12, bottom + if compact { 4 } else { 8 }, room, 4);
    let progress = if preview.ready {
        1.
    } else {
        preview.progress.clamp(0., 1.)
    };
    let fill = (f64::from(room) * progress).round() as i32;
    if fill > 0 {
        let start = if preview.right {
            track.x
        } else {
            track.x + room - fill
        };
        item(rect(start, track.y, fill, 4), 2, accent, 1., None);
    }
    item(track, 2, white, 0.17, None);

    // The destination is above every other silhouette, even for floating
    // windows that overlap. The three marks stand in for window controls.
    if let Some(tile) = project(preview.landing, usable, map) {
        if tile.width >= 32 && tile.height >= 20 {
            for dx in [5, 10, 15] {
                item(
                    rect(tile.x + dx, tile.y + 5, 3, 3),
                    1,
                    palette.text_on_accent,
                    0.52,
                    None,
                );
            }
        }
        item(tile, 5, accent, if preview.ready { 1. } else { 0.84 }, None);
    }
    for &window in preview.windows.iter().rev() {
        if let Some(tile) = project(window, usable, map) {
            item(tile, 5, palette.text_secondary, 0.54, None);
        }
    }
    item(stage, 10, palette.surface_window, 0.88, None);
    item(
        rect(x, y, width, height),
        18,
        palette.surface_panel,
        0.96,
        None,
    );
    item(
        rect(x - 1, y - 1, width + 2, height + 2),
        19,
        white,
        0.23,
        None,
    );
    item(
        rect(x - 1, y + 2, width + 2, height + 2),
        19,
        palette.surface_window,
        0.21,
        None,
    );
}

use smithay::{backend::renderer::gles::GlesRenderer, output::Output};

use crate::{State, render::Frame, windows::rectangle};

impl State {
    pub(crate) fn edge_preview_elements(
        &self,
        renderer: &mut GlesRenderer,
        output: &Output,
    ) -> Vec<Frame> {
        let Some(preview) = self.edge_preview(output) else {
            return Vec::new();
        };
        let accent = Mode::Dark
            .palette_with(nodalia_theme::Accent::Nodalix)
            .accent_default;
        let mut frames = Vec::new();
        paint(
            &preview,
            self.usable_area(output),
            accent,
            |area, radius, color, alpha, name| {
                let area = rectangle(area).to_f64();
                frames.extend(match name {
                    Some(text) => self.name_picture(renderer, output, text, area, color, alpha),
                    None => {
                        self.card_picture(renderer, output, area, f64::from(radius), color, alpha)
                    }
                });
            },
        );
        frames
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preview(landing: Area) -> Preview<'static> {
        Preview {
            right: true,
            number: 12,
            progress: 0.25,
            ready: false,
            reveal: 1.,
            overflow: false,
            landing,
            windows: &[],
        }
    }

    #[test]
    fn silhouettes_are_clipped_to_the_destination_monitor() {
        let screen = rect(-1920, -180, 1920, 1000);
        let map = rect(-270, 320, 192, 100);
        let left = project(rect(-2400, -300, 1440, 2500), screen, map);
        let right = project(rect(-960, -180, 1600, 1000), screen, map);
        assert_eq!(left, Some(rect(-269, 321, 94, 98)));
        assert_eq!(right, Some(rect(-173, 321, 94, 98)));
        for absent in [
            rect(0, 0, 20, 20),
            rect(-400, 0, 0, 720),
            rect(i32::MAX, 0, i32::MAX, 40),
        ] {
            assert_eq!(project(absent, screen, map), None);
        }
    }

    #[test]
    fn the_card_stays_inside_the_output_and_clear_of_the_pointer() {
        let accent = Mode::Dark.palette().accent_default;
        for (w, h) in [(180, 120), (240, 160), (1080, 1920), (3440, 1440)] {
            let screen = rect(-w, -h / 2, w, h);
            for right in [true, false] {
                for reveal in [0., 0.1, 0.75, 1.] {
                    let p = Preview {
                        right,
                        reveal,
                        overflow: true,
                        windows: &[screen],
                        ..preview(screen)
                    };
                    let mut visible = false;
                    paint(&p, screen, accent, |area, radius, _, alpha, _| {
                        assert!(area.width > 0 && area.height > 0);
                        assert!(area.x >= screen.x && area.x + area.width <= 0);
                        assert!(area.y >= screen.y && area.y + area.height <= screen.y + h);
                        let gap = if right {
                            -area.x - area.width
                        } else {
                            area.x - screen.x
                        };
                        assert!(gap >= 43);
                        assert!(radius * 2 <= area.width.min(area.height));
                        assert!(alpha > 0. && alpha <= reveal);
                        visible = true;
                    });
                    assert_eq!(visible, reveal > 0.);
                }
            }
        }
    }

    #[test]
    fn a_confirmed_destination_changes_the_action_and_fills_the_track() {
        let screen = rect(0, 32, 1280, 664);
        let accent = Mode::Dark.palette().accent_default;
        for ready in [false, true] {
            let p = Preview {
                ready,
                overflow: ready,
                ..preview(screen)
            };
            let mut labels = Vec::new();
            let mut bars = Vec::new();
            paint(&p, screen, accent, |area, _, _, _, name| {
                if let Some(text) = name {
                    labels.push(text.to_owned());
                } else if area.height == 4 {
                    bars.push(area);
                }
            });
            assert_eq!(labels[0], "Escritorio 12");
            if ready {
                assert_eq!(labels[1..], ["No cabe en el contiguo", "Suelta para mover"]);
                assert_eq!(bars[0], bars[1]);
            } else {
                assert_eq!(labels[1..], ["Mantén en el borde"]);
                assert_eq!(bars[0].x, bars[1].x);
                assert_eq!(
                    bars[0].width,
                    (f64::from(bars[1].width) * p.progress).round() as i32
                );
            }
        }
    }
}
