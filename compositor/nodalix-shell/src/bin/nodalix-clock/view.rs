// SPDX-License-Identifier: GPL-3.0-or-later
//! What the clock's menu looks like: the past notifications and the month, under the date.

mod history;

use crate::agenda::State;
use chrono::{Datelike, Months, NaiveDate, NaiveDateTime};
use egui::{
    Align2, CursorIcon, FontId, Key, Modifiers, Rect, Response, ScrollArea, Sense, Stroke, Ui,
    UiBuilder, pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};
use nodalia_theme::{Palette, for_egui::color};

use nodalix_shell::dates as model;

/// A past notification.
#[derive(Clone, Debug, PartialEq)]
pub struct Past {
    pub id: u32,
    pub opens: bool,
    pub app: String,
    pub summary: String,
    pub body: String,
    pub at: NaiveDateTime,
}

/// The things that can be pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Open(u32),
    Read(u32),
    Launch(u32),
    Back,
    Remove(u32),
    Clear,
    Search,
    ClearSearch,
    Before,
    After,
    Today,
    Day(NaiveDate),
    ShowMonth,
    ShowHistory,
    ShowAgenda,
    OpenCalendar,
    NewEvent,
    Refresh,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Stay,
    Close,
    Remove(u32),
    Clear,
    Activate(u32),
    Calendar(NaiveDate),
    Draft(NaiveDate),
    Refresh,
}

const LIST: f32 = 360.0;
const WIDTH: f32 = LIST + 290.0;
const HEIGHT: f32 = 362.0;
const MARGIN: f32 = 8.0;
const PAD: f32 = 16.0;
const GAP: f32 = 8.0;
const DAY: f32 = 32.0;
const NOTICE: f32 = 68.0;

#[derive(Default)]
pub struct View {
    /// Painted menu and the full area that dismisses it on an outside click.
    pub card: Option<(Rect, Rect)>,
    /// How many months away from today's the calendar is.
    month: i32,
    history: history::History,
    reading: Option<u32>,
    inbox_generation: u64,
    newest: Option<u32>,
    selected: Option<NaiveDate>,
    tab: Option<Spot>,
    pub agenda: State,
    pub open_failed: bool,
    /// Where each thing was on the last frame.
    pub spots: Vec<(Spot, Rect)>,
}

impl View {
    pub fn reset_inbox(&mut self) {
        self.inbox_generation = self.inbox_generation.wrapping_add(1);
        self.history = history::History::default();
        self.reading = None;
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        palette: &Palette,
        now: NaiveDateTime,
        past: &[Past],
    ) -> Outcome {
        self.spots.clear();
        self.newest = past.first().map(|n| n.id);
        let lost = self
            .reading
            .is_some_and(|id| !past.iter().any(|n| n.id == id));
        if lost {
            self.reading = None;
            // A key intended for the old detail must not open another notice.
            ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        }
        let whole = ui.max_rect();
        let outside = ui.interact(whole, ui.scope_id().with("outside"), Sense::click());
        if ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            if self.reading.take().is_some() {
                if self.history.searching() {
                    self.history.focus();
                }
                ui.ctx().request_repaint();
            } else if self.tab == Some(Spot::ShowHistory) && self.history.searching() {
                self.history.reset();
                self.history.focus();
                ui.ctx().request_repaint();
            } else {
                return Outcome::Close;
            }
        }
        if !past.is_empty() && ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::F)) {
            self.reading = None;
            self.tab = Some(Spot::ShowHistory);
            self.history.focus();
        }
        let today = now.date();
        if ui.input_mut(|input| input.consume_key(Modifiers::CTRL, Key::N)) {
            return Outcome::Draft(self.selected.unwrap_or(today));
        }
        if self.reading.is_none() && !self.history.focused(ui) && self.keys(ui, today) {
            return Outcome::Calendar(self.selected.unwrap_or(today));
        }
        let size = (whole.size() - vec2(MARGIN * 2.0, MARGIN * 2.0))
            .min(vec2(WIDTH, HEIGHT))
            .max(vec2(1.0, 1.0));
        let card = Rect::from_min_size(
            pos2(whole.center().x - size.x / 2.0, whole.top() + MARGIN),
            size,
        );
        self.card = Some((card, whole));
        ui.painter()
            .add(nodalix_shell::theme::card(ui.ctx(), card, palette));
        let compact = card.width() < 564.0;
        let split = card.left() + LIST.min(card.width() - 268.0);
        let mut left = if compact {
            card
        } else {
            ui.painter().vline(
                split,
                card.shrink(PAD).y_range(),
                Stroke::new(1.0, color(palette.border_subtle)),
            );
            Rect::from_min_max(card.min, pos2(split, card.bottom()))
        }
        .shrink(if compact { 10.0 } else { PAD });
        if left.width() < 156.0 || left.height() < 100.0 {
            return if outside.clicked() {
                Outcome::Close
            } else {
                Outcome::Stay
            };
        }
        let tab = self.tab.unwrap_or({
            if compact {
                Spot::ShowMonth
            } else if past.is_empty() {
                Spot::ShowAgenda
            } else {
                Spot::ShowHistory
            }
        });
        let mut active = if !compact && tab == Spot::ShowMonth {
            Spot::ShowAgenda
        } else {
            tab
        };
        let buttons = [
            (Spot::ShowAgenda, "Agenda".to_owned()),
            (
                Spot::ShowHistory,
                if past.is_empty() || left.width() < 252.0 {
                    "Avisos".into()
                } else {
                    format!("Avisos · {}", past.len())
                },
            ),
            (Spot::ShowMonth, "Mes".to_owned()),
        ];
        let count = if compact { 3 } else { 2 };
        let width = (left.width() + 4.0) / count as f32;
        for (i, (spot, name)) in buttons.iter().take(count).enumerate() {
            let at = left.min + vec2(i as f32 * width, 0.0);
            let area = Rect::from_min_size(at, vec2(width - 4.0, 30.0));
            if *spot == active {
                let selected =
                    color(palette.control_bg).lerp_to_gamma(color(palette.accent_default), 0.15);
                ui.painter().rect_filled(area, 9.0, selected);
            }
            if self.words(ui, palette, *spot, area, name) {
                active = *spot;
                self.tab = Some(active);
                ui.ctx().request_repaint();
            }
        }
        left.min.y += 39.0;
        if !compact {
            self.calendar(
                ui,
                palette,
                Rect::from_min_max(pos2(split, card.top()), card.max).shrink(PAD),
                today,
            );
        }
        if active != Spot::ShowHistory || past.is_empty() {
            self.history.hide(ui);
            self.reading = None;
        }
        let mut outcome = match active {
            Spot::ShowMonth => {
                self.calendar(ui, palette, left, today);
                Outcome::Stay
            }
            Spot::ShowHistory => self.notices(ui, palette, left, now, past),
            _ => self.events(ui, palette, left, today),
        };
        let beyond = |at: egui::Pos2| !card.contains(at);
        if outside.clicked() && outside.interact_pointer_pos().is_some_and(beyond) {
            outcome = Outcome::Close;
        }
        outcome
    }

    fn spot(&mut self, ui: &Ui, spot: Spot, area: Rect) -> Response {
        self.spots.push((spot, area));
        // A new top row cancels an in-flight "Borrar" press. Row gestures
        // stay attached to their own key across unrelated arrivals.
        let first = (spot == Spot::Clear).then_some(self.newest);
        ui.interact(
            area,
            ui.scope_id()
                .with((self.inbox_generation, first, format!("{spot:?}"))),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand)
    }

    /// A button that is only words.
    fn words(&mut self, ui: &Ui, palette: &Palette, spot: Spot, area: Rect, says: &str) -> bool {
        let response = self.spot(ui, spot, area);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, says));
        let primary = matches!(spot, Spot::Launch(_));
        if primary {
            let fill = if response.hovered() || response.has_focus() {
                palette.accent_hover
            } else {
                palette.accent_default
            };
            ui.painter().rect_filled(area, 9., color(fill));
        } else if response.hovered() || response.has_focus() {
            ui.painter()
                .rect_filled(area, 8.0, color(palette.control_bg_hover));
        }
        ui.painter().text(
            area.center(),
            Align2::CENTER_CENTER,
            says,
            FontId::proportional(14.0),
            color(if primary {
                palette.text_on_accent
            } else {
                palette.text_primary
            }),
        );
        response.clicked()
    }

    fn notices(
        &mut self,
        ui: &mut Ui,
        palette: &Palette,
        area: Rect,
        now: NaiveDateTime,
        past: &[Past],
    ) -> Outcome {
        if let Some(notice) = past.iter().find(|notice| Some(notice.id) == self.reading) {
            self.history.hide(ui);
            return self.detail(ui, palette, area, now, notice);
        }
        let mut outcome = Outcome::Stay;
        if past.is_empty() {
            self.history.reset();
            ui.painter().text(
                area.center(),
                Align2::CENTER_CENTER,
                "No hay avisos",
                FontId::proportional(14.0),
                color(palette.text_secondary),
            );
            return outcome;
        }
        let tools = Rect::from_min_size(pos2(area.right() - 72.0, area.top()), vec2(72.0, 32.0));
        let search = Rect::from_min_max(area.min, pos2(tools.left() - 4.0, tools.bottom()));
        self.spots.push((Spot::Search, search));
        let results = self.history.filter(ui, search, palette, past);
        if self.history.focused(ui) {
            self.tab = Some(Spot::ShowHistory);
        }
        if self.history.searching() {
            // Deleting all history is never offered while some entries are hidden.
            if self.words(ui, palette, Spot::ClearSearch, tools, "Limpiar") {
                self.history.reset();
                self.history.focus();
                ui.ctx().request_repaint();
            }
        } else if self.words(ui, palette, Spot::Clear, tools, "Borrar") {
            outcome = Outcome::Clear;
        }
        if let Some(id) = results.preview {
            self.read_notice(ui, id);
            return Outcome::Stay;
        }
        if let Some(id) = results.activate {
            return Outcome::Activate(id);
        }
        let list = Rect::from_min_max(area.min + vec2(0.0, 32.0 + GAP), area.max);
        if results.items.is_empty() {
            self.history.keep(&[]);
            ui.painter().text(
                list.center(),
                Align2::CENTER_CENTER,
                "Sin coincidencias",
                FontId::proportional(14.0),
                color(palette.text_secondary),
            );
            return Outcome::Stay;
        }
        let mut child = ui.new_child(UiBuilder::new().max_rect(list));
        child.set_clip_rect(list.intersect(ui.clip_rect()));
        let mut visible = Vec::new();
        ScrollArea::vertical()
            .id_salt("notices")
            .min_scrolled_height(0.0)
            .animated(false)
            .auto_shrink(false)
            .show(&mut child, |ui| {
                let seen = ui.clip_rect();
                for notice in results.items {
                    let size = vec2(ui.available_width(), NOTICE);
                    let (row, _) = ui.allocate_exact_size(size, Sense::hover());
                    let selected = results.highlighted == Some(notice.id);
                    if selected && results.reveal {
                        ui.scroll_to_rect(row, None);
                    }
                    if !row.intersects(seen) {
                        continue;
                    }
                    visible.push(notice.id);
                    // What is scrolled out of sight cannot be pressed.
                    let shown = row.intersect(seen);
                    let open = self.spot(ui, Spot::Open(notice.id), shown);
                    let fill = if open.hovered() {
                        palette.control_bg_hover
                    } else {
                        palette.control_bg
                    };
                    ui.painter().rect_filled(row, 12.0, color(fill));
                    if selected {
                        ui.painter().rect_stroke(
                            row,
                            12.0,
                            Stroke::new(1.5, color(palette.accent_default)),
                            egui::StrokeKind::Inside,
                        );
                    }
                    self.history.paint(ui, row, notice, now);
                    let cross = Rect::from_min_size(
                        pos2(row.right() - 30.0, row.top() + 6.0),
                        vec2(24.0, 24.0),
                    );
                    if seen.contains_rect(cross) {
                        let close = self.spot(ui, Spot::Remove(notice.id), cross);
                        if close.hovered() {
                            ui.painter().circle_filled(
                                cross.center(),
                                12.0,
                                color(palette.control_bg_pressed),
                            );
                        }
                        times(ui, palette, cross.center());
                        if close.clicked() {
                            outcome = Outcome::Remove(notice.id);
                        }
                    }
                    let more = cross.translate(vec2(0., 32.));
                    if seen.contains_rect(more) {
                        let read = self.spot(ui, Spot::Read(notice.id), more);
                        read.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Button, true, "Leer aviso")
                        });
                        if read.hovered() || read.has_focus() {
                            ui.painter().circle_filled(
                                more.center(),
                                12.,
                                color(palette.control_bg_pressed),
                            );
                        }
                        nodalix_shell::signs::MORE.paint(
                            ui,
                            more.shrink(4.),
                            palette.text_secondary,
                        );
                        if read.on_hover_text("Leer aviso · Ctrl+Intro").clicked() {
                            self.read_notice(ui, notice.id);
                        }
                    }
                    if open.clicked() && !notice.opens {
                        self.read_notice(ui, notice.id);
                    } else if open.clicked() {
                        outcome = Outcome::Activate(notice.id);
                    }
                }
            });
        self.history.keep(&visible);
        outcome
    }

    fn read_notice(&mut self, ui: &Ui, id: u32) {
        self.tab = Some(Spot::ShowHistory);
        self.reading = Some(id);
        self.history.hide(ui);
        ui.ctx().request_repaint();
    }

    fn detail(
        &mut self,
        ui: &mut Ui,
        palette: &Palette,
        area: Rect,
        now: NaiveDateTime,
        notice: &Past,
    ) -> Outcome {
        let back = Rect::from_min_size(area.min, vec2(58., 30.));
        if self.words(ui, palette, Spot::Back, back, "Volver") {
            self.reading = None;
            if self.history.searching() {
                self.history.focus();
            }
            ui.ctx().request_repaint();
            return Outcome::Stay;
        }
        let close = Rect::from_min_size(area.right_top() - vec2(30., 0.), vec2(30., 30.));
        let dismiss = self.spot(ui, Spot::Remove(notice.id), close);
        dismiss
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Descartar aviso"));
        if dismiss.hovered() || dismiss.has_focus() {
            ui.painter()
                .circle_filled(close.center(), 13., color(palette.control_bg_hover));
        }
        times(ui, palette, close.center());
        if dismiss.on_hover_text("Descartar aviso").clicked() {
            return Outcome::Remove(notice.id);
        }
        if notice.opens {
            let launch = Rect::from_min_size(close.min - vec2(64., 0.), vec2(60., 30.));
            if self.words(ui, palette, Spot::Launch(notice.id), launch, "Abrir")
                || ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter))
            {
                return Outcome::Activate(notice.id);
            }
        }
        let panel = Rect::from_min_max(area.min + vec2(0., 38.), area.max);
        ui.painter()
            .rect_filled(panel, 12., color(palette.control_bg));
        let inside = panel.shrink2(vec2(12., 10.));
        let mut child = ui.new_child(UiBuilder::new().max_rect(inside));
        child.set_clip_rect(inside.intersect(ui.clip_rect()));
        ScrollArea::vertical()
            .id_salt(("detail", self.inbox_generation, notice.id))
            .min_scrolled_height(0.)
            .animated(false)
            .auto_shrink(false)
            .show(&mut child, |ui| {
                let ago = model::ago(now, notice.at);
                let from = if notice.app.is_empty() {
                    ago
                } else {
                    format!("{} · {ago}", notice.app)
                };
                for (line, size, ink) in [
                    (&from, 12., palette.text_secondary),
                    (&notice.summary, 16., palette.text_primary),
                    (&notice.body, 14., palette.text_primary),
                ] {
                    if line.is_empty() {
                        continue;
                    }
                    let text = ui.painter().layout(
                        line.clone(),
                        FontId::proportional(size),
                        color(ink),
                        ui.available_width().max(1.),
                    );
                    let (at, _) = ui.allocate_exact_size(text.size(), Sense::hover());
                    ui.painter().galley(at.min, text, color(ink));
                    ui.add_space(4.);
                }
                let page = (inside.height() - 20.).max(20.);
                let full = ui.min_rect().height();
                for (key, step) in [
                    (Key::ArrowDown, -32.),
                    (Key::ArrowUp, 32.),
                    (Key::PageDown, -page),
                    (Key::PageUp, page),
                    (Key::End, -full),
                    (Key::Home, full),
                ] {
                    if ui.input_mut(|input| input.consume_key(Modifiers::NONE, key)) {
                        ui.scroll_with_delta(vec2(0., step));
                    }
                }
            });
        Outcome::Stay
    }

    pub fn first(&self, today: NaiveDate) -> NaiveDate {
        let start = model::month_from(today, self.month);
        start
            .checked_sub_days(chrono::Days::new(
                start.weekday().num_days_from_monday().into(),
            ))
            .unwrap_or(start)
    }

    fn select(&mut self, today: NaiveDate, day: NaiveDate) {
        if !(2..=9998).contains(&day.year()) {
            return;
        }
        self.month = (day.year() - today.year()) * 12 + day.month0() as i32 - today.month0() as i32;
        self.selected = (day != today).then_some(day);
        self.tab = Some(Spot::ShowAgenda);
        self.open_failed = false;
    }

    fn turn(&mut self, today: NaiveDate, next: bool) {
        let from = self.selected.unwrap_or(today);
        let day = if next {
            from.checked_add_months(Months::new(1))
        } else {
            from.checked_sub_months(Months::new(1))
        };
        if let Some(day) = day {
            let tab = self.tab;
            self.select(today, day);
            self.tab = tab;
        }
    }

    fn keys(&mut self, ui: &Ui, today: NaiveDate) -> bool {
        let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        for (key, step) in [
            (Key::ArrowLeft, -1),
            (Key::ArrowRight, 1),
            (Key::ArrowUp, -7),
            (Key::ArrowDown, 7),
        ] {
            if pressed(key) {
                if let Some(day) = self
                    .selected
                    .unwrap_or(today)
                    .checked_add_signed(chrono::Duration::days(step))
                {
                    self.select(today, day);
                }
                ui.ctx().request_repaint();
                return false;
            }
        }
        if pressed(Key::Home) {
            self.select(today, today);
        } else if pressed(Key::PageUp) {
            self.turn(today, false);
        } else if pressed(Key::PageDown) {
            self.turn(today, true);
        } else {
            return pressed(Key::Enter);
        }
        ui.ctx().request_repaint();
        false
    }

    fn events(&mut self, ui: &mut Ui, palette: &Palette, area: Rect, today: NaiveDate) -> Outcome {
        let day = self.selected.unwrap_or(today);
        let action = Rect::from_min_size(
            pos2(area.left(), area.bottom() - 30.0),
            vec2(area.width(), 30.0),
        );
        let short = action.width() < 260.0;
        let mut open = action;
        open.max.x = action.center().x - 3.0;
        let mut new = action;
        new.min.x = action.center().x + 3.0;
        ui.painter()
            .rect_filled(new, 8.0, color(palette.control_bg_pressed));
        if self.words(
            ui,
            palette,
            Spot::NewEvent,
            new,
            if short { "Nuevo" } else { "Nuevo evento" },
        ) {
            return Outcome::Draft(day);
        }
        if self.words(
            ui,
            palette,
            Spot::OpenCalendar,
            open,
            if short { "Abrir" } else { "Abrir Calendario" },
        ) {
            return Outcome::Calendar(day);
        }
        let mut title_width = area.width() - 10.0;
        if !matches!(self.agenda, State::Loading) {
            let retry = matches!(self.agenda, State::Unavailable)
                || matches!(&self.agenda, State::Ready(page) if page.partial);
            let button = Rect::from_min_size(area.right_top() - vec2(88.0, 0.0), vec2(88.0, 26.0));
            title_width -= button.width();
            if self.words(
                ui,
                palette,
                Spot::Refresh,
                button,
                if retry { "Reintentar" } else { "Actualizar" },
            ) || ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::F5))
            {
                return Outcome::Refresh;
            }
        }
        let title = if day == today {
            match &self.agenda {
                State::Ready(page) if !page.partial => match page.on(day).len() {
                    0 => "Hoy".into(),
                    1 => "Hoy · 1 evento".into(),
                    count => format!("Hoy · {count} eventos"),
                },
                _ => "Hoy".into(),
            }
        } else {
            model::day_name(day)
        };
        let text = |at, label: &str, size, ink, width| {
            let mut job = LayoutJob::simple_singleline(
                label.to_owned(),
                FontId::proportional(size),
                color(ink),
            );
            job.wrap = TextWrapping::truncate_at_width(width);
            let line = ui.painter().layout_job(job);
            ui.painter().galley(at, line, color(ink));
        };
        text(
            area.min + vec2(4.0, 3.0),
            &title,
            16.0,
            palette.text_primary,
            title_width,
        );
        let (items, message) = match &self.agenda {
            State::Loading => (&[][..], "Consultando Calendario…"),
            State::Unavailable => (&[][..], "Calendario no disponible"),
            State::Ready(page) => (
                page.on(day),
                if page.partial {
                    "Agenda incompleta"
                } else {
                    "Sin eventos"
                },
            ),
        };
        let partial = matches!(&self.agenda, State::Ready(page) if page.partial);
        let warning = if self.open_failed {
            Some("No se pudo abrir Calendario")
        } else if partial && !items.is_empty() {
            Some(message)
        } else {
            None
        };
        let mut list = Rect::from_min_max(
            area.min + vec2(0.0, 30.0),
            action.right_top() - vec2(0.0, 4.0),
        );
        if let Some(label) = warning {
            list.max.y -= 20.0;
            text(
                list.left_bottom() + vec2(4.0, 2.0),
                label,
                12.0,
                palette.text_secondary,
                area.width() - 10.0,
            );
        }
        if list.height() < 20.0 {
            return Outcome::Stay;
        }
        if items.is_empty() {
            text(
                list.left_center() + vec2(4.0, -8.0),
                message,
                14.0,
                palette.text_secondary,
                area.width() - 10.0,
            );
            return Outcome::Stay;
        }
        let mut child = ui.new_child(UiBuilder::new().max_rect(list));
        child.set_clip_rect(list.intersect(ui.clip_rect()));
        ScrollArea::vertical()
            .id_salt(("events", day))
            .auto_shrink(false)
            .show(&mut child, |ui| {
                for event in items {
                    let (row, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 49.0), Sense::hover());
                    if !row.intersects(ui.clip_rect()) {
                        continue;
                    }
                    let paint = ui.painter();
                    paint.rect_filled(row, 10.0, color(palette.control_bg));
                    paint.rect_filled(
                        Rect::from_min_size(row.min + vec2(9.0, 9.0), vec2(3.0, 31.0)),
                        1.5,
                        color(palette.accent_default),
                    );
                    for (line, y, size, ink) in [
                        (&event.time, 6.0, 12.0, palette.text_secondary),
                        (&event.title, 22.0, 14.0, palette.text_primary),
                    ] {
                        let mut job = LayoutJob::simple_singleline(
                            line.clone(),
                            FontId::proportional(size),
                            color(ink),
                        );
                        job.wrap = TextWrapping::truncate_at_width(row.width() - 30.0);
                        let galley = paint.layout_job(job);
                        paint.galley(row.min + vec2(20.0, y), galley, color(ink));
                    }
                }
            });
        Outcome::Stay
    }

    fn calendar(&mut self, ui: &Ui, palette: &Palette, area: Rect, today: NaiveDate) {
        let month = model::month_from(today, self.month);
        let title = Rect::from_min_size(area.min, vec2(area.width(), 32.0));
        if self.words(ui, palette, Spot::Today, title, &model::day_name(today)) {
            self.select(today, today);
            ui.ctx().request_repaint();
        }
        let top = title.bottom() + GAP;
        let arrow = |x: f32| Rect::from_min_size(pos2(x, top), vec2(32.0, 32.0));
        ui.painter().text(
            pos2(area.center().x, top + 16.0),
            Align2::CENTER_CENTER,
            model::month_name(month),
            FontId::proportional(14.0),
            color(palette.text_primary),
        );
        for (spot, at, says, by) in [
            (Spot::Before, arrow(area.left()), "‹", -1),
            (Spot::After, arrow(area.right() - 32.0), "›", 1),
        ] {
            if self.words(ui, palette, spot, at, says) {
                self.turn(today, by > 0);
                ui.ctx().request_repaint();
            }
        }
        let cell = area.width() / 7.0;
        let top = top + 32.0 + GAP;
        let height = ((area.bottom() - top - 24.0) / 6.0).clamp(0.0, DAY);
        if height < 14.0 {
            return;
        }
        let small = FontId::proportional(12.0);
        for (column, letter) in ["L", "M", "X", "J", "V", "S", "D"].iter().enumerate() {
            ui.painter().text(
                pos2(area.left() + (column as f32 + 0.5) * cell, top + 10.0),
                Align2::CENTER_CENTER,
                letter,
                small.clone(),
                color(palette.text_secondary),
            );
        }
        for (place, day) in model::weeks(month).into_iter().enumerate() {
            let centre = pos2(
                area.left() + ((place % 7) as f32 + 0.5) * cell,
                top + 24.0 + ((place / 7) as f32 + 0.5) * height,
            );
            let response = self.spot(
                ui,
                Spot::Day(day),
                Rect::from_center_size(centre, vec2(cell, height)),
            );
            if response.clicked() {
                self.select(today, day);
                ui.ctx().request_repaint();
            }
            let chosen = self.selected.unwrap_or(today) == day;
            let radius = height.min(cell) * 0.48;
            let ink = if chosen {
                ui.painter()
                    .circle_filled(centre, radius, color(palette.accent_default));
                palette.text_on_accent
            } else if day == today {
                palette.accent_default
            } else if day.month() == month.month() {
                palette.text_primary
            } else {
                palette.text_tertiary
            };
            if response.hovered() && !chosen {
                ui.painter()
                    .circle_filled(centre, radius, color(palette.control_bg_hover));
            }
            if self.agenda.has(day) && height >= 20.0 {
                let dot = if chosen {
                    palette.text_on_accent
                } else {
                    palette.accent_default
                };
                ui.painter()
                    .circle_filled(centre + vec2(0.0, radius - 3.5), 1.8, color(dot));
            }
            ui.painter().text(
                centre - vec2(0.0, 1.5),
                Align2::CENTER_CENTER,
                day.day(),
                FontId::proportional(13.0_f32.min(height * 0.52)),
                color(ink),
            );
        }
    }
}

/// The cross that takes one away.
fn times(ui: &Ui, palette: &Palette, centre: egui::Pos2) {
    let ink = Stroke::new(1.5, color(palette.text_secondary));
    for (x, y) in [(4.0, 4.0), (4.0, -4.0)] {
        ui.painter()
            .line_segment([centre - vec2(x, y), centre + vec2(x, y)], ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton, Pos2, RawInput};
    use nodalia_theme::{Accent, Mode};

    struct Screen {
        ctx: egui::Context,
        view: View,
        past: Vec<Past>,
        size: egui::Vec2,
    }

    fn now() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 24)
            .unwrap()
            .and_hms_opt(14, 0, 0)
            .unwrap()
    }

    impl Screen {
        fn new(count: u32) -> Self {
            let past = (1..=count)
                .map(|id| Past {
                    id,
                    opens: true,
                    app: "Buzón".into(),
                    summary: format!("Correo {id}"),
                    body: "Una línea".into(),
                    at: now(),
                })
                .collect();
            let mut screen = Self {
                ctx: egui::Context::default(),
                view: View::default(),
                past,
                size: vec2(1280.0, 720.0),
            };
            screen.frame(Vec::new());
            screen
        }

        fn frame(&mut self, events: Vec<Event>) -> Outcome {
            let palette = Mode::Light.palette_with(Accent::Nodalix);
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                events,
                ..RawInput::default()
            };
            let mut outcome = Outcome::Stay;
            let mut frame = self.ctx.run_ui(input, |ui| {
                outcome = self.view.show(ui, &palette, now(), &self.past);
            });
            frame.textures_delta.clear();
            outcome
        }

        fn find(&self, spot: Spot) -> Option<Rect> {
            let found = self.view.spots.iter().find(|(found, _)| *found == spot);
            found.map(|(_, area)| *area)
        }

        fn click_at(&mut self, at: Pos2) -> Outcome {
            let button = |pressed| Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(at)]);
            let down = self.frame(vec![button(true)]);
            let up = self.frame(vec![button(false)]);
            self.frame(Vec::new());
            if up == Outcome::Stay { down } else { up }
        }

        fn click(&mut self, spot: Spot) -> Outcome {
            let at = self.find(spot).expect("on screen").center();
            self.click_at(at)
        }
    }

    #[test]
    fn selecting_a_day_opens_calendar_and_preserves_history() {
        let mut screen = Screen::new(4);
        let picked = now().date().succ_opt().unwrap();
        assert_eq!(screen.click(Spot::Day(picked)), Outcome::Stay);
        assert!(screen.find(Spot::Clear).is_none());
        assert_eq!(screen.click(Spot::OpenCalendar), Outcome::Calendar(picked));
        screen.click(Spot::ShowHistory);
        assert_eq!(screen.click(Spot::Open(1)), Outcome::Activate(1));
        screen.click(Spot::ShowAgenda);
        assert_eq!(screen.click(Spot::OpenCalendar), Outcome::Calendar(picked));
    }

    #[test]
    fn six_weeks_fit_and_all_tabs_work_on_narrow_displays() {
        for (width, height) in [
            (240.0, 300.0),
            (336.0, 380.0),
            (479.0, 400.0),
            (578.0, 360.0),
            (600.0, 340.0),
            (1280.0, 720.0),
        ] {
            let mut screen = Screen::new(20);
            screen.size = vec2(width, height);
            screen.frame(Vec::new());
            screen.frame(Vec::new());
            let (card, whole) = screen.view.card.unwrap();
            assert!(whole.contains_rect(card));
            assert_eq!(
                screen
                    .view
                    .spots
                    .iter()
                    .filter(|(s, _)| matches!(s, Spot::Day(_)))
                    .count(),
                42
            );
            for (s, r) in &screen.view.spots {
                assert!(
                    card.expand(0.1).contains_rect(*r),
                    "{s:?} {r:?} outside {card:?}"
                );
            }
            screen.click(Spot::Day(now().date()));
            let open = screen.find(Spot::OpenCalendar).unwrap();
            let new = screen.find(Spot::NewEvent).unwrap();
            assert!(open.right() < new.left() && card.contains_rect(new));
            assert_eq!(screen.click(Spot::NewEvent), Outcome::Draft(now().date()));
            assert_eq!(
                screen.click(Spot::OpenCalendar),
                Outcome::Calendar(now().date())
            );
            screen.click(Spot::ShowHistory);
            assert_eq!(screen.click(Spot::Clear), Outcome::Clear);
            if width < 580.0 {
                screen.click(Spot::ShowMonth);
                assert!(screen.find(Spot::Today).is_some());
            }
        }
    }

    #[test]
    fn the_keyboard_crosses_new_year_and_resets_to_today() {
        let mut screen = Screen::new(0);
        let press = |key| {
            vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }]
        };
        screen.frame(press(Key::ArrowDown));
        screen.frame(press(Key::ArrowRight));
        let jan = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
        assert_eq!(screen.view.selected, Some(jan));
        assert_eq!(
            screen.view.first(now().date()),
            NaiveDate::from_ymd_opt(2026, 12, 28).unwrap()
        );
        assert_eq!(screen.frame(press(Key::Enter)), Outcome::Calendar(jan));
        screen.frame(press(Key::PageDown));
        assert_eq!(screen.view.selected, NaiveDate::from_ymd_opt(2027, 2, 1));
        screen.frame(press(Key::Home));
        assert_eq!(screen.view.month, 0);
        assert_eq!(
            screen.frame(press(Key::Enter)),
            Outcome::Calendar(now().date())
        );
    }

    #[test]
    fn refreshing_does_not_change_the_selected_day_or_launch_an_editor() {
        let mut screen = Screen::new(0);
        let picked = now().date().succ_opt().unwrap();
        screen.click(Spot::Day(picked));
        assert!(screen.find(Spot::Refresh).is_none());
        screen.view.agenda = State::Unavailable;
        screen.frame(vec![]);
        assert_eq!(screen.click(Spot::Refresh), Outcome::Refresh);
        assert_eq!(screen.click(Spot::NewEvent), Outcome::Draft(picked));
        let key = |key, modifiers| {
            vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }]
        };
        assert_eq!(screen.frame(key(Key::N, Modifiers::NONE)), Outcome::Stay);
        assert_eq!(
            screen.frame(key(Key::N, Modifiers::CTRL | Modifiers::COMMAND)),
            Outcome::Draft(picked)
        );
        assert_eq!(
            screen.frame(key(Key::F5, Modifiers::NONE)),
            Outcome::Refresh
        );
        assert_eq!(screen.view.selected, Some(picked));
    }

    #[test]
    fn a_notification_can_be_opened_or_taken_away() {
        let mut screen = Screen::new(2);
        assert_eq!(screen.click(Spot::Open(2)), Outcome::Activate(2));
        assert_eq!(screen.click(Spot::Remove(1)), Outcome::Remove(1));
        assert_eq!(screen.click(Spot::Clear), Outcome::Clear);
    }

    fn press(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn full_text_keeps_search_and_a_live_arrival_does_not_switch_notices() {
        let mut screen = Screen::new(4);
        screen.past[1].body = "Primera línea\nOtra línea de texto\n".repeat(10);
        screen.frame(vec![shortcut(Key::F)]);
        screen.frame(vec![Event::Text("correo 2".into())]);
        assert_eq!(screen.frame(vec![shortcut(Key::Enter)]), Outcome::Stay);
        screen.frame(vec![]);
        assert_eq!(screen.view.reading, Some(2));
        assert!(screen.find(Spot::Clear).is_none());
        let mut fresh = screen.past[1].clone();
        fresh.id = 42;
        screen.past.insert(0, fresh);
        screen.frame(vec![press(Key::PageDown)]);
        assert_eq!(screen.view.selected, None);
        assert!(screen.find(Spot::Launch(2)).is_some());
        assert!(screen.find(Spot::Launch(42)).is_none());
        assert_eq!(screen.frame(vec![press(Key::Escape)]), Outcome::Stay);
        screen.frame(vec![]);
        assert!(screen.find(Spot::ClearSearch).is_some());
        assert!(screen.find(Spot::Open(1)).is_none());
        assert!(screen.find(Spot::Open(42)).is_some());
        assert_eq!(screen.frame(vec![press(Key::Enter)]), Outcome::Activate(2));
    }

    #[test]
    fn reading_an_informational_notice_never_invokes_an_action() {
        let mut screen = Screen::new(2);
        screen.past[0].opens = false;
        screen.past[0].body = "Aviso ".repeat(65);
        screen.size = vec2(240., 300.);
        screen.frame(vec![]);
        screen.click(Spot::ShowHistory);
        assert_eq!(screen.click(Spot::Open(1)), Outcome::Stay);
        assert_eq!(screen.view.reading, Some(1));
        assert!(screen.find(Spot::Launch(1)).is_none());
        assert!(screen.find(Spot::Back).is_some());
        assert_eq!(screen.frame(vec![press(Key::Enter)]), Outcome::Stay);
        assert_eq!(screen.frame(vec![press(Key::End)]), Outcome::Stay);
        let card = screen.view.card.unwrap().0;
        for (spot, rect) in &screen.view.spots {
            assert!(card.contains_rect(*rect), "{spot:?}");
        }
        assert_eq!(screen.click(Spot::Back), Outcome::Stay);
        screen.click(Spot::Search);
        assert_eq!(screen.frame(vec![press(Key::Enter)]), Outcome::Stay);
        screen.frame(vec![]);
        assert_eq!(screen.click(Spot::Remove(1)), Outcome::Remove(1));
    }

    #[test]
    fn preview_open_and_removal_are_independent_and_a_lost_item_cannot_open_another() {
        let mut screen = Screen::new(3);
        assert_eq!(screen.click(Spot::Read(2)), Outcome::Stay);
        assert_eq!(screen.view.reading, Some(2));
        assert_eq!(screen.click(Spot::Launch(2)), Outcome::Activate(2));
        assert_eq!(screen.click(Spot::Remove(2)), Outcome::Remove(2));
        screen.past.remove(1);
        assert_eq!(screen.frame(vec![press(Key::Enter)]), Outcome::Stay);
        assert_eq!(screen.view.reading, None);
        assert!(screen.find(Spot::Open(3)).is_some());
        screen.click(Spot::Read(1));
        screen.view.reset_inbox();
        assert_eq!(screen.view.reading, None);
    }

    #[test]
    fn a_new_notice_during_the_clear_press_cancels_the_click() {
        let mut screen = Screen::new(3);
        let pos = screen.find(Spot::Clear).unwrap().center();
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        screen.frame(vec![Event::PointerMoved(pos)]);
        assert_eq!(screen.frame(vec![button(true)]), Outcome::Stay);
        let mut arrived = screen.past[0].clone();
        arrived.id = 41;
        screen.past.insert(0, arrived);
        assert_eq!(screen.frame(vec![button(false)]), Outcome::Stay);
        assert_eq!(screen.click(Spot::Clear), Outcome::Clear);
    }

    #[test]
    fn search_matches_app_title_and_body_and_never_deletes_hidden_items() {
        let mut screen = Screen::new(4);
        screen.past[2].body = "Reunión mañana".into();
        screen.click(Spot::Search);
        screen.frame(vec![Event::Text("BUZON 3 reunion".into())]);
        assert!(screen.find(Spot::Open(3)).is_some());
        assert!(screen.find(Spot::Open(1)).is_none());
        assert!(screen.find(Spot::Clear).is_none());
        assert_eq!(screen.click(Spot::ClearSearch), Outcome::Stay);
        assert!(screen.find(Spot::Open(1)).is_some());
        assert!(screen.find(Spot::Clear).is_some());
    }

    fn shortcut(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::CTRL | Modifiers::COMMAND,
        }
    }

    #[test]
    fn editing_a_filter_can_be_undone_and_redone_without_changing_the_date() {
        let mut screen = Screen::new(3);
        screen.frame(vec![shortcut(Key::F)]);
        screen.frame(vec![Event::Text("2".into())]);
        assert!(screen.find(Spot::Open(2)).is_some());
        screen.frame(vec![shortcut(Key::A)]);
        screen.frame(vec![Event::Text("3".into())]);
        assert!(screen.find(Spot::Open(3)).is_some());
        assert!(screen.find(Spot::Open(2)).is_none());
        screen.frame(vec![shortcut(Key::Z)]);
        assert!(screen.find(Spot::Open(2)).is_some());
        assert!(screen.find(Spot::Open(3)).is_none());
        screen.frame(vec![shortcut(Key::Y)]);
        assert_eq!(screen.frame(vec![press(Key::Enter)]), Outcome::Activate(3));
        assert_eq!(screen.view.selected, None);
    }

    #[test]
    fn searching_owns_the_keyboard_and_a_new_notice_does_not_steal_selection() {
        let mut screen = Screen::new(5);
        screen.click(Spot::ShowAgenda);
        screen.frame(vec![shortcut(Key::F)]);
        screen.frame(vec![Event::Text("correo".into())]);
        assert!(screen.find(Spot::ClearSearch).is_some());
        screen.frame(vec![press(Key::ArrowDown)]);
        assert_eq!(screen.view.selected, None);
        let mut arrived = screen.past[0].clone();
        arrived.id = 42;
        screen.past.insert(0, arrived);
        screen.frame(vec![]);
        assert_eq!(screen.frame(vec![press(Key::Enter)]), Outcome::Activate(2));
        screen.frame(vec![Event::Text(" sin resultados".into())]);
        assert_eq!(screen.frame(vec![press(Key::Enter)]), Outcome::Stay);
        assert!(screen.find(Spot::Open(1)).is_none());
        assert_eq!(screen.frame(vec![press(Key::Escape)]), Outcome::Stay);
        assert!(screen.find(Spot::Open(42)).is_some());
        assert_eq!(screen.frame(vec![press(Key::Escape)]), Outcome::Close);
    }

    #[test]
    fn keyboard_scroll_reaches_the_last_result_and_resets_to_the_first() {
        let mut screen = Screen::new(40);
        screen.click(Spot::Search);
        for _ in 0..45 {
            screen.frame(vec![press(Key::ArrowDown)]);
        }
        screen.frame(vec![]);
        assert!(screen.find(Spot::Open(40)).is_some());
        assert_eq!(screen.frame(vec![press(Key::Enter)]), Outcome::Activate(40));
        screen.frame(vec![Event::Text("Correo 2".into())]);
        screen.frame(vec![]);
        assert!(screen.find(Spot::Open(2)).is_some());
        assert_eq!(screen.frame(vec![press(Key::Enter)]), Outcome::Activate(2));
    }

    #[test]
    fn removing_the_highlighted_notice_never_redirects_enter() {
        let mut screen = Screen::new(4);
        screen.click(Spot::Search);
        screen.frame(vec![press(Key::ArrowDown)]);
        screen.past.remove(1);
        assert_eq!(screen.frame(vec![press(Key::Enter)]), Outcome::Stay);
        assert_eq!(screen.frame(vec![press(Key::Enter)]), Outcome::Activate(1));
    }

    #[test]
    fn narrowing_the_menu_preserves_search_and_hides_calendar_shortcuts() {
        let mut screen = Screen::new(9);
        screen.click(Spot::Search);
        screen.frame(vec![Event::Text("9".into())]);
        screen.size = vec2(240.0, 300.0);
        screen.frame(vec![]);
        assert!(screen.find(Spot::Open(9)).is_some());
        assert!(screen.find(Spot::Open(1)).is_none());
        assert_eq!(screen.frame(vec![press(Key::Enter)]), Outcome::Activate(9));
        screen.click(Spot::ShowMonth);
        assert_eq!(
            screen.frame(vec![press(Key::Enter)]),
            Outcome::Calendar(now().date())
        );
    }

    #[test]
    fn with_none_there_is_nothing_to_clear() {
        let screen = Screen::new(0);
        assert_eq!(screen.find(Spot::Clear), None);
    }

    #[test]
    fn many_notifications_stay_inside_the_screen() {
        let screen = Screen::new(40);
        for (spot, area) in &screen.view.spots {
            assert!(area.bottom() <= 720.0, "{spot:?} at {area:?}");
        }
    }

    #[test]
    fn the_arrows_turn_the_month_and_the_title_brings_today_back() {
        let mut screen = Screen::new(0);
        screen.click(Spot::After);
        assert_eq!(screen.view.month, 1);
        screen.click(Spot::Before);
        screen.click(Spot::Before);
        assert_eq!(screen.view.month, -1);
        screen.click(Spot::Today);
        assert_eq!(screen.view.month, 0);
    }

    #[test]
    fn it_closes_with_escape_or_a_press_outside() {
        let mut screen = Screen::new(1);
        let escape = Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        assert_eq!(screen.frame(vec![escape]), Outcome::Close);
        assert_eq!(screen.click_at(pos2(20.0, 600.0)), Outcome::Close);
        // Inside the card, on no button, it stays.
        let day = screen.find(Spot::Today).unwrap();
        assert_eq!(
            screen.click_at(day.center() + vec2(0.0, 60.0)),
            Outcome::Stay
        );
    }
}
