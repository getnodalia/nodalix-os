// SPDX-License-Identifier: GPL-3.0-or-later
//! What the clock's menu looks like: the past notifications and the month, under the date.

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
    pub app: String,
    pub summary: String,
    pub body: String,
    pub at: NaiveDateTime,
}

/// The things that can be pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Open(u32),
    Remove(u32),
    Clear,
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
    selected: Option<NaiveDate>,
    tab: Option<Spot>,
    pub agenda: State,
    pub open_failed: bool,
    /// Where each thing was on the last frame.
    pub spots: Vec<(Spot, Rect)>,
}

impl View {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        palette: &Palette,
        now: NaiveDateTime,
        past: &[Past],
    ) -> Outcome {
        self.spots.clear();
        let whole = ui.max_rect();
        let outside = ui.interact(whole, ui.scope_id().with("outside"), Sense::click());
        if ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            return Outcome::Close;
        }
        let today = now.date();
        if ui.input_mut(|input| input.consume_key(Modifiers::CTRL, Key::N)) {
            return Outcome::Draft(self.selected.unwrap_or(today));
        }
        if self.keys(ui, today) {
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
                ui.painter()
                    .rect_filled(area, 9.0, color(palette.control_bg_pressed));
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
        ui.interact(
            area,
            ui.scope_id().with(format!("{spot:?}")),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand)
    }

    /// A button that is only words.
    fn words(&mut self, ui: &Ui, palette: &Palette, spot: Spot, area: Rect, says: &str) -> bool {
        let response = self.spot(ui, spot, area);
        if response.hovered() {
            ui.painter()
                .rect_filled(area, 8.0, color(palette.control_bg_hover));
        }
        ui.painter().text(
            area.center(),
            Align2::CENTER_CENTER,
            says,
            FontId::proportional(14.0),
            color(palette.text_primary),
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
        let mut outcome = Outcome::Stay;
        if past.is_empty() {
            ui.painter().text(
                area.center(),
                Align2::CENTER_CENTER,
                "No hay avisos",
                FontId::proportional(14.0),
                color(palette.text_secondary),
            );
            return outcome;
        }
        ui.painter().text(
            area.left_top() + vec2(4.0, 16.0),
            Align2::LEFT_CENTER,
            "Avisos",
            FontId::proportional(16.0),
            color(palette.text_primary),
        );
        let clear = Rect::from_min_size(pos2(area.right() - 72.0, area.top()), vec2(72.0, 32.0));
        if self.words(ui, palette, Spot::Clear, clear, "Borrar") {
            outcome = Outcome::Clear;
        }
        let list = Rect::from_min_max(area.min + vec2(0.0, 32.0 + GAP), area.max);
        let mut child = ui.new_child(UiBuilder::new().max_rect(list));
        child.set_clip_rect(list.intersect(ui.clip_rect()));
        ScrollArea::vertical()
            .id_salt("notices")
            .auto_shrink(false)
            .show(&mut child, |ui| {
                let seen = ui.clip_rect();
                for notice in past {
                    let size = vec2(list.width(), NOTICE);
                    let (row, _) = ui.allocate_exact_size(size, Sense::hover());
                    if !row.intersects(seen) {
                        continue;
                    }
                    // What is scrolled out of sight cannot be pressed.
                    let shown = row.intersect(seen);
                    let open = self.spot(ui, Spot::Open(notice.id), shown);
                    let fill = if open.hovered() {
                        palette.control_bg_hover
                    } else {
                        palette.control_bg
                    };
                    ui.painter().rect_filled(row, 12.0, color(fill));
                    words_of(ui, palette, row, notice, now);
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
                    if open.clicked() {
                        outcome = Outcome::Activate(notice.id);
                    }
                }
            });
        outcome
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

/// What a past notification says: its program and time, its summary and the start of the body.
fn words_of(ui: &Ui, palette: &Palette, row: Rect, notice: &Past, now: NaiveDateTime) {
    let painter = ui.painter().with_clip_rect(
        Rect::from_min_max(row.min, pos2(row.right() - 34.0, row.bottom()))
            .intersect(ui.clip_rect()),
    );
    let ago = model::ago(now, notice.at);
    let from = if notice.app.is_empty() {
        ago
    } else {
        format!("{} · {ago}", notice.app)
    };
    let lines = [
        (from, 11.0, palette.text_tertiary, 8.0),
        (notice.summary.clone(), 14.0, palette.text_primary, 24.0),
        (
            notice.body.replace('\n', " "),
            12.0,
            palette.text_secondary,
            44.0,
        ),
    ];
    for (says, size, ink, down) in lines {
        // One line each, ended with an ellipsis when it does not fit.
        let mut line = LayoutJob::simple_singleline(says, FontId::proportional(size), color(ink));
        line.wrap = TextWrapping::truncate_at_width(row.width() - 46.0);
        let line = painter.layout_job(line);
        painter.galley(row.min + vec2(12.0, down), line, color(ink));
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
