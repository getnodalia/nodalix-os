// SPDX-License-Identifier: GPL-3.0-or-later
//! Desktop widgets. The host supplies the date, monotonic clock and sampled data.
mod canvas;
mod controls;
pub mod feeds;
mod model;
mod nodalia;
pub mod policy;
pub mod projects;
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
    pub actions: projects::Actions,
    pub transport: Option<crate::media::WidgetCommand>,
    pub art: tiles::Artwork,
    pub gpu_samples: VecDeque<f32>,
    pub page: usize,
    pub programs: bool,
    pub settings: bool,
    pub status: policy::Status,
    pub change: policy::Change,
    pub applying: bool,
    pub islands: Vec<[i32; 4]>,
}

const MARGIN: f32 = 20.;
const HEADER: f32 = 70.;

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
    fn height_range(&self, data: &Data) -> (f32, f32) {
        match self {
            Self::Week => (66., 214.),
            Self::Focus => (98., 144.),
            Self::Usage => (110., 244.),
            Self::Gpu => (96., 224.),
            Self::Weather => (112., 184.),
            Self::Git | Self::Recent => (64., 218.),
            Self::Shelf => (76., 152.),
            Self::App(id) => {
                let (min, _, max) = nodalia::dimensions(data, id);
                (min, max)
            }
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
            Self::App(id) => nodalia::dimensions(data, id).1,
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
    if r.height() >= 157. {
        let first = today.with_day(1).unwrap_or(today);
        let offset = first.weekday().num_days_from_monday() as usize;
        let title = if r.height() >= 184. {
            label(
                ui,
                r.min + vec2(15., 17.),
                dates::month_name(today),
                14.,
                color(palette.text_primary),
            );
            24.
        } else {
            0.
        };
        let rows = (offset
            + first
                .iter_days()
                .take_while(|d| d.month() == today.month())
                .count())
        .div_ceil(7);
        let step = (r.height() - 32. - title) / rows as f32;
        let x = |i: usize| r.left() + r.width() * (i as f32 + 0.5) / 7.;
        for (i, day) in ["L", "M", "X", "J", "V", "S", "D"].into_iter().enumerate() {
            painter.text(
                pos2(x(i), r.top() + title + 15.),
                Align2::CENTER_CENTER,
                day,
                FontId::proportional(11.),
                color(palette.text_secondary),
            );
        }
        for (i, day) in first
            .iter_days()
            .take_while(|d| d.month() == today.month())
            .enumerate()
        {
            let slot = i + offset;
            let at = pos2(
                x(slot % 7),
                r.top() + title + 25. + step * ((slot / 7) as f32 + 0.5),
            );
            let ink = if day == today {
                painter.circle_filled(at, step.min(25.) / 2., color(palette.accent_default));
                palette.surface_panel
            } else if slot % 7 >= 5 {
                palette.text_secondary
            } else {
                palette.text_primary
            };
            painter.text(
                at,
                Align2::CENTER_CENTER,
                day.day().to_string(),
                FontId::proportional(13.),
                color(ink),
            );
        }
        return;
    }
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
    if r.height() >= 122. {
        let elapsed = timer.minutes * 60 - seconds;
        let track = Rect::from_min_size(pos2(left, r.bottom() - 14.), vec2(r.width() - 28., 4.));
        p.rect_filled(track, 2., color(palette.border_default));
        let progress = elapsed as f32 / (timer.minutes * 60) as f32;
        p.rect_filled(
            Rect::from_min_size(track.min, vec2(progress * track.width(), 4.)),
            2.,
            color(palette.accent_default),
        );
        if r.height() >= 136. {
            label(
                ui,
                pos2(left, y + 109.),
                format!("{:02}:{:02} transcurridos", elapsed / 60, elapsed % 60),
                11.,
                secondary,
            );
        }
    }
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
        let chart = Rect::from_min_size(
            pos2(left, r.top() + 87.),
            vec2(r.width() / 2. - 28., r.height() - 98.),
        );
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
            if let Some(subtitle) = nodalia::role(id).subtitle() {
                at.y -= 8.;
                tiles::line(
                    ui,
                    at + vec2(0., 18.),
                    row.right() - at.x - 55.,
                    subtitle,
                    11.,
                    color(palette.text_secondary),
                );
            }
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
        vec!["Widgets", "Apps", "Perfil"]
    } else {
        PROFILES.into_iter().map(Profile::name).collect()
    };
    let step = width / names.len() as f32;
    let chosen = if board.editing {
        if board.settings {
            2
        } else {
            usize::from(board.programs)
        }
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
                board.settings = i == 2;
            } else {
                board.layout.select(PROFILES[i]);
                board.change = policy::Change {
                    power: true,
                    banners: true,
                };
                board.applying = true;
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
        self.islands.clear();
        let max = ui.max_rect();
        let start = max.min + vec2(MARGIN, MARGIN);
        let width = (max.width() - 2. * MARGIN).clamp(1., 312.);
        let folded = self.layout.folded || width < 260. || max.height() < 272.;
        let settings = self.settings && self.editing;
        let editing = self.editing;
        let mut kinds = self.layout.order.clone();
        if self.editing {
            if settings {
                kinds.clear();
            } else if self.programs {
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
        let per_page = (budget / 48.).floor() as usize;
        let bounds = canvas::bounds(max);
        let mut layouts = if folded || editing {
            Vec::new()
        } else {
            canvas::pages(bounds, width, &kinds, &self.data)
        };
        let page_count = if layouts.is_empty() {
            kinds.len().div_ceil(per_page).max(1)
        } else {
            layouts.len()
        };
        self.page = self.page.min(page_count - 1);
        if !folded && page_count > 1 {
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
                        .page(self.page, page_count, dy, now)
                });
            }
        }
        let visible = if editing {
            &kinds[self.page * per_page..((self.page + 1) * per_page).min(kinds.len())]
        } else {
            &[][..]
        };
        let content = if settings {
            budget.min(284.)
        } else {
            48. * kinds.len().clamp(1, per_page) as f32
        };
        let mut tiles = if layouts.is_empty() {
            Vec::new()
        } else {
            layouts.swap_remove(self.page)
        };
        let moving = canvas::place(ui, self, &mut tiles, bounds);
        let body = if folded {
            Rect::from_min_size(start, vec2(width.min(148.), 40.))
        } else if editing {
            Rect::from_min_size(start, vec2(width, HEADER + content + 40.))
        } else {
            tiles[0].rect
        }
        .intersect(max);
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
            let month = dates::month_name(today)
                .chars()
                .take(3)
                .collect::<String>()
                .to_lowercase();
            format!("{first}{} {} {month}", letters.as_str(), today.day())
        };
        label(ui, anchor, title, 20., ink);
        if editing {
            anchor.y += 23.;
            let caption = if settings {
                format!("Perfil de {}", self.layout.profile.name())
            } else {
                format!("{} · Elige y ordena tarjetas", self.layout.profile.name())
            };
            label(ui, anchor, caption, 12., color(palette.text_secondary));
        } else {
            controls::status(ui, palette, body, self);
        }
        let center = pos2(inner.right() - 19., body.top() + 32.);
        if self.editing {
            let done = Rect::from_center_size(center - vec2(18., 0.), vec2(68., 32.));
            if hit(ui, palette, done, "done") {
                self.editing = false;
                self.page = 0;
                self.programs = false;
                self.settings = false;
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
                self.settings = false;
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
            let hot = Rect::from_min_max(inner.min + vec2(0., 4.), edit + vec2(-20., 4.));
            if hit(ui, palette, hot, "calendar") {
                launch = Some(vec!["nodalix-calendar".into()]);
            }
            let status = Rect::from_min_max(
                pos2(hot.left(), hot.bottom()),
                pos2(hot.right(), body.top() + 62.),
            );
            if hit(ui, palette, status, "status") {
                self.settings = true;
                self.editing = true;
                self.programs = false;
                self.page = 0;
                ui.ctx().request_repaint();
            }
        }
        let area = Rect::from_min_size(
            pos2(inner.left(), body.top() + HEADER + 36.),
            vec2(inner.width(), content),
        );
        if settings {
            controls::settings(ui, palette, area, self);
        } else if editing {
            if visible.is_empty() {
                label(
                    ui,
                    area.min + vec2(10., 20.),
                    "Sin aplicaciones disponibles",
                    13.,
                    color(palette.text_secondary),
                );
            }
            editor(ui, palette, area, self, visible);
        } else {
            canvas::grip(ui, palette, body, moving == Some(0));
            let mut cards: Vec<_> = tiles.iter().enumerate().skip(1).collect();
            cards.sort_by_key(|(i, _)| Some(*i) == moving);
            for (i, tile) in cards {
                if let Some(kind) = &tile.kind {
                    launch = tiles::card(ui, palette, tile.rect, self, kind, today, now).or(launch);
                    canvas::grip(ui, palette, tile.rect, moving == Some(i));
                    canvas::handles(ui, palette, tile.rect, kind, moving == Some(i));
                }
            }
        }
        let tabs = Rect::from_min_size(
            pos2(inner.left(), body.top() + HEADER - 4.),
            vec2(inner.width(), 30.),
        );
        if self.editing == editing {
            selector(ui, palette, tabs, self, page_count);
        }
        if moving.is_some() {
            self.actions.request = None;
            self.transport = None;
        }
        (body, launch.filter(|_| moving.is_none()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Event, Modifiers, PointerButton, RawInput};
    use nodalia_theme::Mode;

    pub(super) fn screen(height: f32) -> impl Fn(&mut Board, f32, f32) -> Option<Vec<String>> {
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
            let screen =
                |height| canvas::bounds(Rect::from_min_size(Pos2::ZERO, vec2(352., height)));
            let normal = canvas::pages(screen(720. - 32.), 312., &layout.order, &data);
            assert_eq!(normal.len(), 1);
            let groups = canvas::pages(screen(320.), 312., &layout.order, &data);
            assert!(groups.len() > 1);
            assert_eq!(
                groups
                    .into_iter()
                    .flatten()
                    .filter_map(|t| t.kind)
                    .collect::<Vec<_>>(),
                layout.order
            );
        }
    }

    #[test]
    fn opening_the_profile_does_not_change_settings_and_reset_is_local() {
        let click = screen(688.);
        let mut board = Board::default();
        board.layout.positions[1].insert("git".into(), [1, 2]);
        click(&mut board, 100., 69.);
        assert!(board.settings && board.editing && !board.change.any());
        click(&mut board, 176., 172.);
        assert!(board.change.power && !board.change.banners);
        assert_eq!(
            board.layout.plans[0].mode,
            policy::Mode::Fixed(policy::Power::Saver)
        );
        click(&mut board, 266., 270.);
        assert_eq!(board.layout.plans[0].banners, Some(false));
        assert!(board.change.banners);
        board.layout.positions[0].insert("week".into(), [10, 20]);
        board.layout.sizes[0].insert("week".into(), [345, 170]);
        board.layout.sizes[1].insert("git".into(), [310, 91]);
        click(&mut board, 155., 353.);
        assert!(board.layout.positions[0].is_empty());
        assert!(board.layout.sizes[0].is_empty());
        assert_eq!(board.layout.sizes[1]["git"], [310, 91]);
        assert_eq!(board.layout.positions[1]["git"], [1, 2]);
    }

    #[test]
    fn installed_programs_are_pinned_to_one_profile_and_resolved_at_click_time() {
        let click = screen(688.);
        let mut board = Board::default();
        board.data.apps.push(feeds::Program {
            id: "browser".into(),
            slot: Default::default(),
            name: "Browser".into(),
            icon: String::new(),
            group: "Internet".into(),
            exec: vec!["browser".into()],
            actions: vec![("Privada".into(), vec!["browser".into(), "--private".into()])],
        });
        click(&mut board, 272., 101.);
        assert_eq!(board.layout.profile, Profile::Play);
        click(&mut board, 267., 52.);
        click(&mut board, 170., 101.);
        assert!(board.editing && board.programs);
        click(&mut board, 288., 148.);
        click(&mut board, 279., 52.);
        let key = Kind::App("browser".into());
        assert!(board.layout.order.contains(&key));
        assert_eq!(click(&mut board, 115., 490.), Some(vec!["browser".into()]));
        assert_eq!(
            click(&mut board, 115., 551.),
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
    fn extra_desktop_actions_page_in_pairs_and_wrap() {
        let click = screen(688.);
        let mut board = Board::default();
        board.layout.order = vec![Kind::App("browser".into())];
        board.data.apps.push(feeds::Program {
            id: "browser".into(),
            name: "Browser".into(),
            icon: String::new(),
            group: String::new(),
            slot: Default::default(),
            exec: vec!["browser".into()],
            actions: (0..5)
                .map(|i| (format!("Action {i}"), vec!["browser".into(), i.to_string()]))
                .collect(),
        });
        for i in [0, 2, 4, 0] {
            assert_eq!(
                click(&mut board, 80., 204.),
                Some(vec!["browser".into(), i.to_string()])
            );
            assert!(click(&mut board, 298., 204.).is_none());
        }
    }

    #[test]
    fn editor_widgets_page_through_files_and_switch_to_local_branches() {
        let click = screen(688.);
        let mut board = Board::default();
        let id = "codigo";
        board.layout.order = vec![Kind::App(id.into())];
        assert!(!board.needs_git());
        board.data.apps.push(feeds::Program {
            id: id.into(),
            name: "Código".into(),
            icon: String::new(),
            group: String::new(),
            exec: vec![id.into()],
            slot: Default::default(),
            actions: vec![],
        });
        assert!(board.needs_git());
        board.data.projects = vec![feeds::Project {
            dir: "/Proyectos/nodui".into(),
            branch: "main".into(),
        }];
        board.data.files = vec!["/tmp/a.rs".into(), "/tmp/b.rs".into(), "/tmp/c.rs".into()];
        assert!(click(&mut board, 253., 166.).is_none());
        assert!(click(&mut board, 100., 209.).is_none());
        assert_eq!(
            board.actions.request.take().unwrap().intent,
            projects::Intent::Recent("/tmp/c.rs".into())
        );
        assert!(click(&mut board, 299., 166.).is_none());
        assert!(click(&mut board, 100., 209.).is_none());
        assert_eq!(
            board.actions.request.take().unwrap().intent,
            projects::Intent::Workspace("/Proyectos/nodui".into())
        );
        board.data.projects.clear();
        assert!(click(&mut board, 100., 209.).is_none());
        assert_eq!(
            board.actions.request.take().unwrap().intent,
            projects::Intent::Recent("/tmp/a.rs".into())
        );
    }

    #[test]
    fn installed_cards_resolve_recent_files_and_gate_playback() {
        use crate::media::{Source, Transport};
        let click = screen(688.);
        let mut board = Board::default();
        board.layout.order = vec![Kind::App("torno".into()), Kind::App("vinilo".into())];
        assert!(!board.needs_files() && board.players().is_empty());
        for id in ["torno", "vinilo"] {
            board.data.apps.push(feeds::Program {
                id: id.into(),
                slot: Default::default(),
                name: id.into(),
                icon: String::new(),
                group: String::new(),
                exec: vec![id.into()],
                actions: vec![],
            });
        }
        assert!(board.needs_files() && board.players() == ["Vinilo"]);
        board.data.files = vec!["/tmp/test.pdf".into(), "/tmp/Modelo 2.STL".into()];
        assert_eq!(click(&mut board, 120., 209.), None);
        assert_eq!(
            board.actions.request.take(),
            Some(projects::Request {
                id: "torno".into(),
                intent: projects::Intent::Recent("/tmp/Modelo 2.STL".into())
            })
        );
        for (x, intent) in [(92., projects::Intent::New), (231., projects::Intent::Open)] {
            assert!(click(&mut board, x, 276.).is_none());
            assert_eq!(
                board.actions.request.take(),
                Some(projects::Request {
                    id: "torno".into(),
                    intent
                })
            );
        }
        assert_eq!(
            click(&mut board, 306., 209.),
            Some(vec![
                "nodalix-archivador".into(),
                "--select".into(),
                "/tmp/Modelo 2.STL".into()
            ])
        );
        assert_eq!(click(&mut board, 100., 165.), Some(vec!["torno".into()]));
        board.data.players.insert(
            "Vinilo",
            Source {
                owner: ":1.8".into(),
                toggle: true,
                ..Source::default()
            },
        );
        click(&mut board, 223., 431.);
        assert!(board.transport.is_none());
        click(&mut board, 176., 431.);
        assert_eq!(
            board.transport.take(),
            Some(("Vinilo", ":1.8".into(), Transport::Toggle))
        );
        assert!(!board.layout.encode().contains("Modelo"));
        assert!(!board.layout.encode().contains(":1.8"));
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
            click(&mut board, 160., 405.),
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
