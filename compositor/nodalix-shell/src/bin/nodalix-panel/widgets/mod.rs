// SPDX-License-Identifier: GPL-3.0-or-later
//! Desktop widgets. The host supplies the date, monotonic clock and sampled data.
mod model;
use chrono::{Datelike, Days, NaiveDate};
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
pub use model::{Focus, History, Kind, Layout};
use model::{KINDS, SAMPLES};
use nodalia_theme::{Palette, for_egui::color};
use nodalix_shell::{dates, signs, theme};
use std::{collections::VecDeque, time::Instant};

#[derive(Default)]
pub struct Board {
    pub layout: Layout,
    pub editing: bool,
    pub focus: Focus,
    pub history: History,
}

const MARGIN: f32 = 20.;
const HEADER: f32 = 70.;
const GAP: f32 = 10.;

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Week => "Semana",
            Self::Focus => "Concentración",
            Self::Usage => "Rendimiento",
        }
    }
    fn height(self) -> f32 {
        match self {
            Self::Week => 66.,
            Self::Focus => 98.,
            Self::Usage => 128.,
        }
    }
}

fn label(ui: &Ui, at: Pos2, text: impl ToString, size: f32, ink: Color32) {
    ui.painter().text(
        at,
        Align2::LEFT_CENTER,
        text.to_string(),
        FontId::proportional(size),
        ink,
    );
}

fn hit(ui: &Ui, palette: &Palette, rect: Rect, key: impl egui::AsIdSalt) -> bool {
    let response = ui.interact(rect, ui.scope_id().with(key), Sense::click());
    let t = theme::emphasis(ui.ctx(), response.id, response.hovered());
    if t > 0. {
        ui.painter().rect_filled(
            rect,
            12.,
            color(palette.control_bg_hover).gamma_multiply(t * 0.7),
        );
    }
    response.clicked()
}

fn week(ui: &Ui, palette: &Palette, r: Rect, today: NaiveDate) {
    let painter = ui.painter();
    let current = today.weekday().num_days_from_monday() as usize;
    let start = today
        .checked_sub_days(Days::new(current as u64))
        .unwrap_or(today);
    for (i, (day, letter)) in start
        .iter_days()
        .zip(["L", "M", "X", "J", "V", "S", "D"])
        .enumerate()
    {
        let center = pos2(r.left() + (i as f32 + 0.5) * r.width() / 7., r.center().y);
        let selected = current == i;
        if selected {
            painter.rect_filled(
                Rect::from_center_size(center, vec2(34., 56.)),
                17.,
                color(palette.accent_default),
            );
        }
        let number = if selected {
            palette.surface_panel
        } else {
            palette.text_primary
        };
        let caption = if selected {
            number
        } else {
            palette.text_secondary
        };
        painter.text(
            center - vec2(0., 11.),
            Align2::CENTER_CENTER,
            letter,
            FontId::proportional(11.),
            color(caption),
        );
        painter.text(
            center + vec2(0., 10.),
            Align2::CENTER_CENTER,
            day.day().to_string(),
            FontId::proportional(15.),
            color(number),
        );
    }
}

fn focus(ui: &Ui, palette: &Palette, r: Rect, timer: &mut Focus, now: Instant) {
    let ink = color(palette.text_primary);
    let secondary = color(palette.text_secondary);
    let p = ui.painter();
    let left = r.left() + 14.;
    let y = r.top();
    let seconds = timer.seconds(now);
    let active = timer.running();
    let changed = seconds != timer.minutes * 60;
    label(
        ui,
        pos2(left, y + 19.),
        if seconds == 0 {
            "Sesión terminada"
        } else {
            "Concentración"
        },
        13.,
        secondary,
    );
    label(
        ui,
        pos2(left - 1., y + 53.),
        format!("{:02}:{:02}", seconds / 60, seconds % 60),
        33.,
        ink,
    );
    for (i, minutes) in [5, 25, 50].into_iter().enumerate() {
        let area = Rect::from_min_size(pos2(left - 5. + i as f32 * 52., y + 70.), vec2(50., 24.));
        if !active && hit(ui, palette, area, ("minutes", minutes)) {
            *timer = Focus::new(minutes);
        }
        let selected = minutes == timer.minutes;
        if selected {
            p.rect_filled(area, 12., color(palette.accent_subtle));
        }
        let tint = if selected {
            palette.accent_text
        } else if active {
            palette.text_tertiary
        } else {
            palette.text_secondary
        };
        p.text(
            area.center(),
            Align2::CENTER_CENTER,
            format!("{minutes} min"),
            FontId::proportional(11.),
            color(tint),
        );
    }
    if changed || active {
        let reset = Rect::from_min_size(pos2(r.right() - 82., y + 68.), vec2(78., 26.));
        if hit(ui, palette, reset, "reset") {
            *timer = Focus::new(timer.minutes);
        }
        p.text(
            reset.center(),
            Align2::CENTER_CENTER,
            "Reiniciar",
            FontId::proportional(12.),
            secondary,
        );
    }
    let center = pos2(r.right() - 43., y + 36.);
    let button = Rect::from_center_size(center, vec2(54., 54.));
    p.circle_filled(center, 22., color(palette.accent_subtle));
    p.circle_stroke(center, 27., Stroke::new(3., color(palette.border_default)));
    let frac = seconds as f32 / (60 * timer.minutes) as f32;
    let points = (0..=72)
        .map(|i| {
            let angle = std::f32::consts::TAU * (i as f32 / 72. * frac - 0.25);
            center + vec2(angle.cos(), angle.sin()) * 27.
        })
        .collect();
    if seconds > 0 {
        p.add(Shape::line(
            points,
            Stroke::new(3., color(palette.accent_default)),
        ));
    }
    if hit(ui, palette, button, "start-pause") {
        timer.toggle(now);
    }
    let glyph = if active { signs::PAUSE } else { signs::PLAY };
    glyph.paint(ui, button, palette.accent_text);
}

fn graph(ui: &Ui, r: Rect, values: &VecDeque<f32>, ink: Color32) {
    let points: Vec<_> = values
        .iter()
        .rev()
        .enumerate()
        .map(|(i, value)| {
            pos2(
                r.right() - i as f32 * r.width() / (SAMPLES - 1) as f32,
                r.bottom() - r.height() * value,
            )
        })
        .collect();
    if let Some(&first) = points.first() {
        let mut mesh = egui::Mesh::default();
        for (i, &point) in points.iter().enumerate() {
            mesh.colored_vertex(point, ink.gamma_multiply(0.28));
            mesh.colored_vertex(pos2(point.x, r.bottom()), Color32::TRANSPARENT);
            if i > 0 {
                let j = 2 * i as u32;
                mesh.add_triangle(j - 2, j - 1, j);
                mesh.add_triangle(j, j - 1, j + 1);
            }
        }
        if points.len() > 1 {
            ui.painter().add(Shape::mesh(mesh));
            ui.painter().add(Shape::line(points, Stroke::new(1.7, ink)));
        }
        ui.painter().circle_filled(first, 2.7, ink);
    }
}

fn usage(ui: &Ui, palette: &Palette, r: Rect, h: &History) {
    let primary = color(palette.text_primary);
    let secondary = color(palette.text_secondary);
    label(ui, r.min + vec2(14., 19.), "Rendimiento", 13., secondary);
    let right = r.right() - 15.;
    ui.painter().text(
        pos2(right, r.top() + 19.),
        Align2::RIGHT_CENTER,
        "Monitor  ↗",
        FontId::proportional(12.),
        color(palette.accent_text),
    );
    let panels = [
        ("CPU", &h.cpu, color(palette.accent_default)),
        ("RAM", &h.ram, Color32::from_rgb(141, 126, 235)),
    ];
    for (i, (name, data, tint)) in panels.into_iter().enumerate() {
        let left = r.left() + 14. + i as f32 * r.width() / 2.;
        let value = data
            .back()
            .map(|v| format!("{:.0} %", v * 100.))
            .unwrap_or_else(|| "—".into());
        ui.painter()
            .circle_filled(pos2(left + 3., r.top() + 46.), 3., tint);
        label(ui, pos2(left + 12., r.top() + 46.), name, 11., secondary);
        label(ui, pos2(left, r.top() + 69.), value, 23., primary);
        let chart = Rect::from_min_size(pos2(left, r.top() + 87.), vec2(r.width() / 2. - 28., 30.));
        graph(ui, chart, data, tint);
    }
}

fn editor(ui: &Ui, palette: &Palette, area: Rect, layout: &mut Layout) {
    let ink = color(palette.text_primary);
    let mut order = layout.order.clone();
    order.extend(KINDS.into_iter().filter(|k| !layout.order.contains(k)));
    for (i, kind) in order.into_iter().enumerate() {
        let row = Rect::from_min_size(area.min + vec2(0., i as f32 * 48.), vec2(area.width(), 44.));
        let enabled = layout.order.contains(&kind);
        let mut toggle = row;
        toggle.min.x += 42.;
        if hit(ui, palette, toggle, ("toggle", kind)) {
            layout.toggle(kind);
        }
        label(
            ui,
            toggle.left_center() + vec2(5., 0.),
            kind.name(),
            14.,
            ink,
        );
        let switch = Rect::from_center_size(row.right_center() - vec2(28., 0.), vec2(34., 20.));
        let bg = if enabled {
            palette.accent_default
        } else {
            palette.border_default
        };
        ui.painter().rect_filled(switch, 10., color(bg));
        ui.painter().circle_filled(
            switch.center() + vec2(if enabled { 7. } else { -7. }, 0.),
            7.,
            Color32::WHITE,
        );
        if enabled && i > 0 {
            let up = Rect::from_center_size(row.left_center() + vec2(20., 0.), vec2(36., 36.));
            if hit(ui, palette, up, ("raise", kind)) {
                layout.raise(kind);
            }
            ui.painter().text(
                up.center(),
                Align2::CENTER_CENTER,
                "↑",
                FontId::proportional(20.),
                ink,
            );
        }
    }
}

impl Board {
    pub fn show(
        &mut self,
        ui: &Ui,
        palette: &Palette,
        today: NaiveDate,
        now: Instant,
    ) -> (Rect, Option<&'static str>) {
        let max = ui.max_rect();
        let start = max.min + vec2(MARGIN, MARGIN);
        let width = (max.width() - 2. * MARGIN).clamp(1., 312.);
        let folded = self.layout.folded || width < 260. || max.height() < 270.;
        let content = if self.editing {
            154.
        } else {
            self.layout
                .order
                .iter()
                .map(|kind| kind.height() + GAP)
                .sum::<f32>()
        };
        let h = if folded { 40. } else { HEADER + content + 2. };
        let desired = vec2(if folded { width.min(148.) } else { width }, h);
        let body = Rect::from_min_size(start, desired).intersect(max);
        let p = ui.painter();
        let ink = color(palette.text_primary);
        p.add(theme::card(ui.ctx(), body, palette));
        if folded {
            let caption = if self.focus.running() {
                let s = self.focus.seconds(now);
                format!("{:02}:{:02}", s / 60, s % 60)
            } else {
                "Widgets".into()
            };
            label(ui, body.left_center() + vec2(16., 0.), caption, 14., ink);
            signs::EXPANDED.paint(
                ui,
                Rect::from_center_size(body.right_center() - vec2(19., 0.), vec2(22., 22.)),
                palette.text_primary,
            );
            if hit(ui, palette, body, "unfold") {
                self.layout.folded = false;
                ui.ctx().request_repaint();
            }
            return (body, None);
        }
        let inner = body.shrink2(vec2(10., 0.));
        let mut launch = None;
        let mut anchor = body.min + vec2(21., 24.);
        let title = if self.editing {
            "Personalizar".to_owned()
        } else {
            let day = dates::day_name(today);
            let name = day.split(',').next().unwrap_or("");
            let mut letters = name.chars();
            let first = letters.next().unwrap_or_default().to_uppercase();
            format!("{first}{} {}", letters.as_str(), today.day())
        };
        let sub = if self.editing {
            "Elige y ordena los widgets".to_owned()
        } else {
            dates::month_name(today)
        };
        label(ui, anchor, title, 21., ink);
        anchor.y += 23.;
        label(ui, anchor, sub, 13., color(palette.text_secondary));
        let center = pos2(inner.right() - 19., body.top() + 32.);
        if self.editing {
            let done = Rect::from_center_size(center - vec2(18., 0.), vec2(68., 32.));
            if hit(ui, palette, done, "done") {
                self.editing = false;
                ui.ctx().request_repaint();
            }
            p.text(
                done.center(),
                Align2::CENTER_CENTER,
                "Listo",
                FontId::proportional(14.),
                color(palette.accent_text),
            );
        } else {
            let edit = center - vec2(36., 0.);
            let button = |point| Rect::from_center_size(point, vec2(32., 32.));
            if hit(ui, palette, button(edit), "edit") {
                self.editing = true;
                ui.ctx().request_repaint();
            }
            if hit(ui, palette, button(center), "fold") {
                self.layout.folded = true;
                ui.ctx().request_repaint();
            }
            let line = Stroke::new(1.6, color(palette.text_secondary));
            for dy in [-4., 4.] {
                p.hline(edit.x - 8.0..=edit.x + 8., edit.y + dy, line);
                p.circle_filled(edit + vec2(dy, dy), 2.6, line.color);
            }
            p.line_segment([center - vec2(6., 0.), center + vec2(6., 0.)], line);
            let hot = Rect::from_min_max(inner.min + vec2(0., 6.), edit + vec2(-20., 26.));
            if hit(ui, palette, hot, "calendar") {
                launch = Some("nodalix-calendar");
            }
        }
        let mut top = body.top() + HEADER - 4.;
        if self.editing {
            let area = Rect::from_min_size(pos2(inner.left(), top), vec2(inner.width(), 144.));
            editor(ui, palette, area, &mut self.layout);
        } else {
            for &kind in &self.layout.order {
                let area = Rect::from_min_size(
                    pos2(inner.left(), top),
                    vec2(inner.width(), kind.height()),
                );
                top += area.height() + GAP;
                if area.bottom() > body.bottom() {
                    break;
                }
                p.rect_filled(
                    area,
                    16.,
                    color(palette.control_bg_hover).gamma_multiply(0.52),
                );
                match kind {
                    Kind::Week => {
                        if hit(ui, palette, area, "week") {
                            launch = Some("nodalix-calendar");
                        }
                        week(ui, palette, area, today);
                    }
                    Kind::Focus => focus(ui, palette, area, &mut self.focus, now),
                    Kind::Usage => {
                        if hit(ui, palette, area, "usage") {
                            launch = Some("nodalix-monitor");
                        }
                        usage(ui, palette, area, &self.history);
                    }
                }
            }
        }
        (body, launch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Event, Modifiers, PointerButton, RawInput};
    use nodalia_theme::Mode;

    #[test]
    fn cards_launch_their_apps_and_customization_survives_folding() {
        let ctx = Context::default();
        let palette = theme::install(&ctx, Mode::Light, None);
        let mut board = Board::default();
        let today = NaiveDate::from_ymd_opt(2026, 12, 30).unwrap();
        let now = Instant::now();
        let click = |board: &mut Board, x, y| {
            let pos = pos2(x, y);
            let mut action = None;
            for pressed in [None, Some(true), Some(false), None] {
                let mut events = vec![Event::PointerMoved(pos)];
                if let Some(pressed) = pressed {
                    events.push(Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    });
                }
                let rect = Rect::from_min_size(Pos2::ZERO, vec2(352., 600.));
                let mut frame = ctx.run_ui(
                    RawInput {
                        screen_rect: Some(rect),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        let (body, next) = board.show(ui, &palette, today, now);
                        assert!(rect.contains_rect(body));
                        action = next.or(action);
                    },
                );
                frame.textures_delta.clear();
            }
            action
        };
        assert_eq!(click(&mut board, 80., 116.), Some("nodalix-calendar"));
        assert_eq!(click(&mut board, 80., 330.), Some("nodalix-monitor"));
        assert_eq!(click(&mut board, 279., 198.), None);
        assert!(board.focus.running());
        click(&mut board, 267., 52.);
        assert!(board.editing);
        click(&mut board, 50., 156.);
        assert_eq!(board.layout.order, [Kind::Focus, Kind::Week, Kind::Usage]);
        click(&mut board, 292., 202.);
        assert_eq!(board.layout.order, [Kind::Focus, Kind::Week]);
        click(&mut board, 279., 52.);
        assert!(!board.editing);
        click(&mut board, 303., 52.);
        assert!(board.layout.folded);
        click(&mut board, 70., 40.);
        assert!(!board.layout.folded && board.focus.running());
        assert_eq!(board.layout.order, [Kind::Focus, Kind::Week]);
    }
}
