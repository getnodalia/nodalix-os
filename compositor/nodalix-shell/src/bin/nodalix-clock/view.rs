// SPDX-License-Identifier: GPL-3.0-or-later
//! What the clock's menu looks like: the past notifications and the month, under the date.

use chrono::{Datelike, NaiveDate, NaiveDateTime};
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Stay,
    Close,
    Remove(u32),
    Clear,
    Activate(u32),
}

const LIST: f32 = 360.0;
const WIDTH: f32 = LIST + 290.0;
const HEIGHT: f32 = 360.0;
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
        let card = Rect::from_min_size(
            pos2(whole.center().x - WIDTH / 2.0, whole.top() + MARGIN),
            vec2(WIDTH, HEIGHT.min(whole.height() - 2.0 * MARGIN)),
        );
        self.card = Some((card, whole));
        ui.painter()
            .add(nodalix_shell::theme::card(ui.ctx(), card, palette));
        let split = card.left() + LIST;
        ui.painter().vline(
            split,
            card.shrink(PAD).y_range(),
            Stroke::new(1.0, color(palette.border_subtle)),
        );
        let left = Rect::from_min_max(card.min, pos2(split, card.bottom())).shrink(PAD);
        let right = Rect::from_min_max(pos2(split, card.top()), card.max).shrink(PAD);
        let mut outcome = self.notices(ui, palette, left, now, past);
        self.calendar(ui, palette, right, now.date());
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
        ScrollArea::vertical()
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

    fn calendar(&mut self, ui: &Ui, palette: &Palette, area: Rect, today: NaiveDate) {
        let month = model::month_from(today, self.month);
        let title = Rect::from_min_size(area.min, vec2(area.width(), 32.0));
        if self.words(ui, palette, Spot::Today, title, &model::day_name(today)) {
            self.month = 0;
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
                self.month = self.month.saturating_add(by);
                ui.ctx().request_repaint();
            }
        }
        let cell = area.width() / 7.0;
        let top = top + 32.0 + GAP;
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
                top + 24.0 + ((place / 7) as f32 + 0.5) * DAY,
            );
            let ink = if day == today {
                ui.painter()
                    .circle_filled(centre, DAY / 2.0 - 1.0, color(palette.accent_default));
                palette.text_on_accent
            } else if day.month() == month.month() {
                palette.text_primary
            } else {
                palette.text_tertiary
            };
            ui.painter().text(
                centre,
                Align2::CENTER_CENTER,
                day.day(),
                FontId::proportional(13.0),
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
            };
            screen.frame(Vec::new());
            screen
        }

        fn frame(&mut self, events: Vec<Event>) -> Outcome {
            let palette = Mode::Light.palette_with(Accent::Nodalix);
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0))),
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
