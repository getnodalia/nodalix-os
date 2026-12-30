// SPDX-License-Identifier: GPL-3.0-or-later
//! Desktop widgets. The host supplies the date, monotonic clock and sampled data.
pub mod feeds;
mod model;
mod tiles;
use chrono::{Datelike, Days, NaiveDate};
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use feeds::Data;
pub use model::{Focus, History, Kind, Layout};
use model::{KINDS, SAMPLES};
use model::{PROFILES, Profile};
use nodalia_theme::{Palette, for_egui::color};
use nodalix_shell::{dates, signs, theme};
use std::{collections::VecDeque, time::Instant};

#[derive(Default)]
pub struct Board {
    pub layout: Layout,
    pub editing: bool,
    pub focus: Focus,
    pub history: History,
    pub data: Data,
    pub art: tiles::Artwork,
    pub gpu_samples: VecDeque<f32>,
    pub page: usize,
    pub programs: bool,
}

const MARGIN: f32 = 20.;
const HEADER: f32 = 70.;
const GAP: f32 = 10.;

impl Kind {
    fn name(&self) -> &str {
        match self {
            Self::Week => "Semana",
            Self::Focus => "Concentración",
            Self::Usage => "Rendimiento",
            Self::Weather => "Tiempo",
            Self::Gpu => "Tarjeta gráfica",
            Self::Git => "Proyectos Git",
            Self::Recent => "Archivos recientes",
            Self::Shelf => "Apps del perfil",
            Self::App(id) => id,
        }
    }
    fn height(&self, data: &Data) -> f32 {
        match self {
            Self::Week => 66.,
            Self::Focus => 98.,
            Self::Usage => 128.,
            Self::Weather => 112.,
            Self::Gpu => 104.,
            Self::Git | Self::Recent => 122.,
            Self::Shelf => 76.,
            Self::App(id) => {
                if data
                    .apps
                    .iter()
                    .any(|a| a.id == *id && !a.actions.is_empty())
                {
                    90.
                } else {
                    56.
                }
            }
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
            color(palette.accent_default).gamma_multiply(t * 0.12),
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

fn editor(ui: &Ui, palette: &Palette, area: Rect, board: &mut Board, order: &[Kind]) {
    let layout = &mut board.layout;
    let ink = color(palette.text_primary);
    for (i, kind) in order.iter().enumerate() {
        let row = Rect::from_min_size(area.min + vec2(0., i as f32 * 48.), vec2(area.width(), 44.));
        let enabled = layout.order.contains(kind);
        let mut toggle = row;
        toggle.min.x += 42.;
        if hit(ui, palette, toggle, ("toggle", kind)) {
            layout.toggle(kind.clone());
        }
        let mut title = kind.name();
        let mut at = toggle.left_center() + vec2(5., 0.);
        if let Kind::App(id) = kind
            && let Some(app) = board.data.apps.iter().find(|p| p.id == *id)
        {
            title = &app.name;
            board.art.icon(
                ui,
                palette,
                app,
                Rect::from_center_size(at + vec2(13., 0.), vec2(26., 26.)),
            );
            at.x += 32.;
        }
        tiles::line(ui, at, row.right() - at.x - 55., title, 14., ink);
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
        if enabled && !board.programs && layout.order.first() != Some(kind) {
            let up = Rect::from_center_size(row.left_center() + vec2(20., 0.), vec2(36., 36.));
            if hit(ui, palette, up, ("raise", kind)) {
                layout.raise(kind.clone());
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

/// Page breaks never cut a graph or split a touch target.
fn pages(
    kinds: &[Kind],
    available: f32,
    editing: bool,
    data: &Data,
) -> Vec<std::ops::Range<usize>> {
    let mut result = Vec::new();
    let mut first = 0;
    let mut height = 0.;
    for (i, kind) in kinds.iter().enumerate() {
        let next = if editing {
            48.
        } else {
            kind.height(data) + GAP
        };
        if i > first && height + next > available {
            result.push(first..i);
            first = i;
            height = 0.;
        }
        height += next;
    }
    result.push(first..kinds.len());
    result
}

/// Keep scrolling local to the output under the pointer. Smooth trackpads
/// produce many events per swipe, so accumulate distance and debounce pages.
#[derive(Clone, Copy, Default)]
struct Scroll {
    distance: f32,
    last: f64,
    ready: f64,
}

impl Scroll {
    fn page(&mut self, current: usize, count: usize, delta: f32, now: f64) -> usize {
        if now < self.ready || delta == 0. {
            return current;
        }
        if now - self.last > 0.3 || self.distance.signum() != delta.signum() {
            self.distance = 0.;
        }
        self.last = now;
        self.distance += delta;
        if self.distance.abs() < 12. {
            return current;
        }
        self.ready = now + 0.22;
        self.distance = 0.;
        if delta < 0. {
            (current + 1).min(count - 1)
        } else {
            current.saturating_sub(1)
        }
    }
}

fn selector(ui: &Ui, palette: &Palette, area: Rect, board: &mut Board, count: usize) {
    let p = ui.painter();
    let width = area.width() - if count > 1 { 76. } else { 0. };
    let names = if board.editing {
        vec!["Widgets", "Programas"]
    } else {
        PROFILES.into_iter().map(Profile::name).collect()
    };
    let step = width / names.len() as f32;
    let chosen = if board.editing {
        usize::from(board.programs)
    } else {
        board.layout.profile as usize
    };
    p.rect_filled(
        Rect::from_min_size(area.min, vec2(width, area.height())),
        15.,
        color(palette.control_bg_pressed).gamma_multiply(0.55),
    );
    for (i, name) in names.into_iter().enumerate() {
        let slot = Rect::from_min_size(
            area.min + vec2(i as f32 * step, 0.),
            vec2(step, area.height()),
        );
        if chosen == i {
            p.rect_filled(slot.shrink(2.), 13., color(palette.surface_raised));
        }
        let ink = if chosen == i {
            palette.accent_text
        } else {
            palette.text_primary
        };
        p.text(
            slot.center(),
            Align2::CENTER_CENTER,
            name,
            FontId::proportional(12.),
            color(ink),
        );
        if hit(ui, palette, slot, ("choose", name)) {
            if board.editing {
                board.programs = i == 1;
            } else {
                board.layout.select(PROFILES[i]);
            }
            board.page = 0;
            ui.ctx().request_repaint();
        }
    }
    if count > 1 {
        let middle = area.right_center() - vec2(36., 0.);
        p.text(
            middle,
            Align2::CENTER_CENTER,
            format!("{}/{}", board.page + 1, count),
            FontId::proportional(11.),
            color(palette.text_primary),
        );
        for (dir, caption) in [(-1., "‹"), (1., "›")] {
            let at = middle + vec2(dir * 24., 0.);
            let slot = Rect::from_center_size(at, vec2(24., area.height()));
            p.text(
                at,
                Align2::CENTER_CENTER,
                caption,
                FontId::proportional(21.),
                color(palette.text_primary),
            );
            if hit(ui, palette, slot, ("page", caption)) {
                board.page = if dir > 0. {
                    (board.page + 1) % count
                } else {
                    (board.page + count - 1) % count
                };
                ui.ctx().request_repaint();
            }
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
    ) -> (Rect, Option<Vec<String>>) {
        let max = ui.max_rect();
        let start = max.min + vec2(MARGIN, MARGIN);
        let width = (max.width() - 2. * MARGIN).clamp(1., 312.);
        let folded = self.layout.folded || width < 260. || max.height() < 272.;
        let editing = self.editing;
        let mut kinds = self.layout.order.clone();
        if self.editing {
            if self.programs {
                kinds = self
                    .data
                    .apps
                    .iter()
                    .map(|app| Kind::App(app.id.clone()))
                    .collect();
            } else {
                kinds.extend(KINDS.into_iter().filter(|k| !self.layout.order.contains(k)));
            }
        }
        // Keep the bottom controls clear of the largest dock and the panel.
        let budget = (max.height() - MARGIN - HEADER - 46. - 92.).max(138.);
        let groups = pages(&kinds, budget, self.editing, &self.data);
        self.page = self.page.min(groups.len() - 1);
        if !folded && groups.len() > 1 {
            let (now, dy) = ui.input(|input| {
                let dy = input
                    .events
                    .iter()
                    .filter_map(|event| match event {
                        egui::Event::MouseWheel { delta, .. } => Some(delta.y),
                        _ => None,
                    })
                    .sum::<f32>();
                (input.time, dy)
            });
            if dy != 0. {
                let id = ui.scope_id().with((
                    "widget-scroll",
                    self.editing,
                    self.programs,
                    self.layout.profile as usize,
                ));
                self.page = ui.ctx().data_mut(|d| {
                    d.get_temp_mut_or_default::<Scroll>(id)
                        .page(self.page, groups.len(), dy, now)
                });
            }
        }
        let visible = &kinds[groups[self.page].clone()];
        let content = if self.editing {
            let count = groups
                .iter()
                .map(std::ops::Range::len)
                .max()
                .unwrap_or_default();
            48. * count.max(1) as f32
        } else if groups.len() > 1 {
            groups
                .iter()
                .map(|g| {
                    kinds[g.clone()]
                        .iter()
                        .map(|k| k.height(&self.data) + GAP)
                        .sum::<f32>()
                })
                .fold(0., f32::max)
        } else {
            visible
                .iter()
                .map(|k| k.height(&self.data) + GAP)
                .sum::<f32>()
                .max(48.)
        };
        let h = if folded { 40. } else { HEADER + content + 40. };
        let desired = vec2(if folded { width.min(148.) } else { width }, h);
        let body = Rect::from_min_size(start, desired).intersect(max);
        let p = ui.painter();
        let ink = color(palette.text_primary);
        p.add(theme::floating(
            ui.ctx(),
            body,
            palette,
            theme::Finish::Desktop,
        ));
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
                self.page = 0;
                self.programs = false;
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
                self.page = 0;
                self.programs = false;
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
                launch = Some(vec!["nodalix-calendar".into()]);
            }
        }
        let mut top = body.top() + HEADER + 36.;
        if visible.is_empty() {
            label(
                ui,
                pos2(inner.left() + 10., top + 20.),
                if self.programs {
                    "Sin aplicaciones disponibles"
                } else {
                    "Añade widgets desde Personalizar"
                },
                13.,
                color(palette.text_secondary),
            );
        } else if editing {
            editor(
                ui,
                palette,
                Rect::from_min_size(pos2(inner.left(), top), vec2(inner.width(), content)),
                self,
                visible,
            );
        } else {
            for kind in visible {
                let area = Rect::from_min_size(
                    pos2(inner.left(), top),
                    vec2(inner.width(), kind.height(&self.data)),
                );
                top += area.height() + GAP;
                launch = tiles::card(ui, palette, area, self, kind, today, now).or(launch);
            }
        }
        let tabs = Rect::from_min_size(
            pos2(inner.left(), body.top() + HEADER - 4.),
            vec2(inner.width(), 30.),
        );
        if self.editing == editing {
            selector(ui, palette, tabs, self, groups.len());
        }
        (body, launch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Event, Modifiers, PointerButton, RawInput};
    use nodalia_theme::Mode;

    fn screen(height: f32) -> impl Fn(&mut Board, f32, f32) -> Option<Vec<String>> {
        let ctx = Context::default();
        let palette = theme::install(&ctx, Mode::Light, None);
        let today = NaiveDate::from_ymd_opt(2026, 12, 30).unwrap();
        let now = Instant::now();
        move |board, x, y| {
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
                let rect = Rect::from_min_size(Pos2::ZERO, vec2(352., height));
                let mut frame = ctx.run_ui(
                    RawInput {
                        screen_rect: Some(rect),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        let (body, next) = board.show(ui, &palette, today, now);
                        assert!(rect.contains_rect(body));
                        action = next.or(action.take());
                    },
                );
                frame.textures_delta.clear();
            }
            action
        }
    }

    #[test]
    fn trackpad_scroll_does_not_skip_pages_or_wrap_the_catalogue() {
        let mut scroll = Scroll::default();
        assert_eq!(scroll.page(0, 3, -7., 1.), 0);
        assert_eq!(scroll.page(0, 3, -6., 1.02), 1);
        assert_eq!(scroll.page(1, 3, -20., 1.04), 1);
        assert_eq!(scroll.page(1, 3, -20., 1.35), 2);
        assert_eq!(scroll.page(2, 3, -20., 1.7), 2);
        assert_eq!(scroll.page(2, 3, 20., 2.2), 1);
        assert_eq!(scroll.page(0, 3, 20., 2.7), 0);
    }

    #[test]
    fn all_presets_fit_at_720p_and_small_displays_page_by_whole_cards() {
        let mut layout = Layout::initial();
        let data = Data::default();
        for profile in PROFILES {
            layout.select(profile);
            let budget = 720. - 32. - MARGIN - HEADER - 46. - 92.;
            assert_eq!(pages(&layout.order, budget, false, &data).len(), 1);
            let groups = pages(&layout.order, 150., false, &data);
            assert!(groups.len() > 1);
            assert_eq!(
                groups.into_iter().flatten().collect::<Vec<_>>(),
                (0..layout.order.len()).collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn installed_programs_are_pinned_to_one_profile_and_resolved_at_click_time() {
        let click = screen(688.);
        let mut board = Board::default();
        board.data.apps.push(feeds::Program {
            id: "browser".into(),
            name: "Browser".into(),
            icon: String::new(),
            group: "Internet".into(),
            exec: vec!["browser".into()],
            actions: vec![("Privada".into(), vec!["browser".into(), "--private".into()])],
        });
        click(&mut board, 272., 101.);
        assert_eq!(board.layout.profile, Profile::Play);
        click(&mut board, 267., 52.);
        click(&mut board, 220., 101.);
        assert!(board.editing && board.programs);
        click(&mut board, 288., 148.);
        click(&mut board, 279., 52.);
        let key = Kind::App("browser".into());
        assert!(board.layout.order.contains(&key));
        assert_eq!(click(&mut board, 115., 490.), Some(vec!["browser".into()]));
        assert_eq!(
            click(&mut board, 115., 533.),
            Some(vec!["browser".into(), "--private".into()])
        );
        click(&mut board, 74., 101.);
        assert!(!board.layout.order.contains(&key));
        board.data.apps.clear();
        click(&mut board, 272., 101.);
        assert!(board.layout.order.contains(&key));
        assert_eq!(click(&mut board, 115., 490.), None);
    }

    #[test]
    fn work_links_keep_paths_as_single_arguments_and_reveal_documents() {
        let click = screen(688.);
        let mut board = Board::default();
        board.data.projects.push(feeds::Project {
            dir: "/Code/a b".into(),
            branch: "main".into(),
        });
        board.data.files.push("/Documentos/test.pdf".into());
        click(&mut board, 174., 101.);
        assert_eq!(
            click(&mut board, 290., 257.),
            Some(vec![
                "nodalix-terminal".into(),
                "--working-directory".into(),
                "/Code/a b".into()
            ])
        );
        assert_eq!(
            click(&mut board, 84., 257.),
            Some(vec!["nodalix-archivador".into(), "/Code/a b".into()])
        );
        assert_eq!(
            click(&mut board, 160., 388.),
            Some(vec![
                "nodalix-archivador".into(),
                "--select".into(),
                "/Documentos/test.pdf".into()
            ])
        );
    }

    #[test]
    fn cards_launch_their_apps_and_customization_survives_folding() {
        let mut board = Board::default();
        let click = screen(600.);
        assert_eq!(
            click(&mut board, 80., 156.),
            Some(vec!["nodalix-calendar".into()])
        );
        assert_eq!(
            click(&mut board, 80., 370.),
            Some(vec!["nodalix-monitor".into()])
        );
        assert_eq!(click(&mut board, 279., 238.), None);
        assert!(board.focus.running());
        click(&mut board, 267., 52.);
        assert!(board.editing);
        click(&mut board, 50., 196.);
        assert_eq!(board.layout.order, [Kind::Focus, Kind::Week, Kind::Usage]);
        click(&mut board, 292., 242.);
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
