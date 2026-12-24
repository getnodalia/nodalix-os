//! The card that edits one event.

use nodalix_base::{dates, format_time};
use nodalix_nui::calendar::{self, Day};
use nodalix_nui::dialogs::{heading, sheet};
use nodalix_nui::forms::{enter, field, foot, row, time, Buttons};
use nodalix_nui::theme::Look;
use nodalix_nui::ui::{self, Id, Ui};
use nodalix_nui::widgets;
use nodalix_pim::date::Date;
use nodalix_pim::eds::Source;
use nodalix_pim::event::{Draft, Event, Occurrence, Repeat};

use crate::i18n::tr;

/// What the person decided.
pub enum Answer {
    /// The event as edited, and the calendar it should be in.
    Save(Draft, String),
    Delete,
}

/// The reminders offered, in minutes before the start.
const ALARMS: &[(Option<u32>, &str)] = &[
    (None, "None"),
    (Some(0), "At the time of the event"),
    (Some(5), "5 minutes before"),
    (Some(10), "10 minutes before"),
    (Some(30), "30 minutes before"),
    (Some(60), "1 hour before"),
    (Some(1440), "1 day before"),
];

fn day_of(date: Date) -> Day {
    (date.year, date.month, date.day)
}

fn date_of((year, month, day): Day, or: Date) -> Date {
    Date::new(year, month, day).unwrap_or(or)
}

fn shown((year, month, day): Day) -> String {
    dates::short_date((year, i32::from(month), i32::from(day)))
}

pub struct Editor {
    turn: u64,
    /// The event and occurrence being edited; `None` for a new one.
    pub target: Option<(Event, Occurrence)>,
    calendars: Vec<Source>,
    calendar: String,
    draft: Draft,
    start: Day,
    end: Day,
    start_time: String,
    end_time: String,
    /// Where the start was, to move the end along with it.
    previous: (Date, u16),
    /// Not drawn yet: a new event's title takes the keyboard when it is.
    fresh: bool,
}

impl Editor {
    pub fn new(
        turn: u64,
        draft: Draft,
        calendar: String,
        calendars: Vec<Source>,
        target: Option<(Event, Occurrence)>,
    ) -> Self {
        Self {
            turn,
            fresh: target.is_none(),
            target,
            calendars,
            calendar,
            start: day_of(draft.start),
            end: day_of(draft.end),
            start_time: format_time(draft.start_minute),
            end_time: format_time(draft.end_minute),
            previous: (draft.start, draft.start_minute),
            draft,
        }
    }

    fn result(&self) -> Draft {
        let mut draft = self.draft.clone();
        draft.summary = draft.summary.trim().to_string();
        draft.location = draft.location.trim().to_string();
        draft.start = date_of(self.start, draft.start);
        draft.end = date_of(self.end, draft.end);
        draft.tidy();
        if draft.summary.is_empty() {
            draft.summary = tr("Untitled event").to_string();
        }
        draft
    }

    /// Moving the start moves the end with it, keeping how long the event is.
    fn follow_start(&mut self) {
        let start = date_of(self.start, self.previous.0);
        let (date, minute) = self.previous;
        if start != date {
            let end = date_of(self.end, start).plus_days(start.number() - date.number());
            self.end = day_of(end);
        }
        if self.draft.start_minute != minute {
            let moved = i32::from(self.draft.start_minute) - i32::from(minute);
            let ends = (i32::from(self.draft.end_minute) + moved).clamp(0, 1439);
            self.draft.end_minute = ends as u16;
            self.end_time = format_time(self.draft.end_minute);
        }
        self.previous = (start, self.draft.start_minute);
    }

    /// What was decided, and whether to leave.
    pub fn show(&mut self, ctx: &ui::Context, look: &Look) -> (Option<Answer>, bool) {
        let id = Id::unique(("event", self.turn));
        let existing = self.target.is_some();
        let mut answer = None;
        let mut cancelled = false;
        let left = sheet(ctx, look, id, 460.0, |ui| {
            heading(ui, look, tr(if existing { "Event" } else { "New event" }));
            let mut title = None;
            let room = (ui.ctx().content_rect().height() - 190.0).max(200.0);
            ui::ScrollArea::vertical().max_height(room).show(ui, |ui| {
                let response = field(ui, look, &mut self.draft.summary, tr("Title"), 1);
                if std::mem::take(&mut self.fresh) {
                    response.request_focus();
                }
                title = Some(response);
                ui.add_space(6.0);
                field(ui, look, &mut self.draft.location, tr("Location"), 1);
                ui.add_space(6.0);
                self.when(ui, look);
                self.choices(ui, look);
                ui.add_space(6.0);
                field(ui, look, &mut self.draft.notes, tr("Notes"), 3);
            });
            let entered = title.is_some_and(|title| enter(ui, &title));
            let words = Buttons {
                accept: tr(if existing { "Save" } else { "Add" }),
                cancel: tr("Cancel"),
                delete: existing.then(|| tr("Delete")),
            };
            let pressed = foot(ui, look, words, true);
            cancelled = pressed.cancel;
            if pressed.delete {
                answer = Some(Answer::Delete);
            } else if pressed.accept || entered {
                answer = Some(Answer::Save(self.result(), self.calendar.clone()));
            }
        });
        (answer, left || cancelled)
    }

    fn when(&mut self, ui: &mut Ui, look: &Look) {
        row(ui, look, tr("All day"), |ui| {
            widgets::switch(ui, look, &mut self.draft.all_day, tr("All day"));
        });
        let timed = !self.draft.all_day;
        // Right to left: the time is placed first, so that it reads after the date.
        row(ui, look, tr("Starts"), |ui| {
            if timed {
                time(
                    ui,
                    look,
                    &mut self.start_time,
                    &mut self.draft.start_minute,
                    tr("Start time"),
                );
            }
            ui.push_id("start", |ui| {
                calendar::date_button(ui, look, &shown(self.start), &mut self.start);
            });
        });
        self.follow_start();
        row(ui, look, tr("Ends"), |ui| {
            if timed {
                time(
                    ui,
                    look,
                    &mut self.end_time,
                    &mut self.draft.end_minute,
                    tr("End time"),
                );
            }
            ui.push_id("end", |ui| {
                calendar::date_button(ui, look, &shown(self.end), &mut self.end);
            });
        });
    }

    fn choices(&mut self, ui: &mut Ui, look: &Look) {
        let mut repeats = vec![
            (Repeat::Never, tr("Never")),
            (Repeat::Daily, tr("Every day")),
            (Repeat::Weekly, tr("Every week")),
            (Repeat::Monthly, tr("Every month")),
            (Repeat::Yearly, tr("Every year")),
        ];
        let kept = self
            .target
            .as_ref()
            .and_then(|(event, occurrence)| event.draft(occurrence));
        if let Some(custom @ Repeat::Custom(_)) = kept.map(|d| d.repeat) {
            repeats.push((custom, tr("Custom")));
        }
        combo(ui, look, tr("Repeats"), &repeats, &mut self.draft.repeat);

        let mut alarms: Vec<(Option<u32>, &str)> = ALARMS
            .iter()
            .map(|(minutes, label)| (*minutes, tr(label)))
            .collect();
        let other;
        if !alarms.iter().any(|(m, _)| *m == self.draft.alarm) {
            let minutes = self.draft.alarm.unwrap_or(0);
            other = format!("{minutes} {}", tr("minutes before"));
            alarms.push((self.draft.alarm, &other));
        }
        combo(ui, look, tr("Alert"), &alarms, &mut self.draft.alarm);

        let calendars: Vec<(String, &str)> = self
            .calendars
            .iter()
            .map(|c| (c.uid.clone(), c.name.as_str()))
            .collect();
        combo(ui, look, tr("Calendar"), &calendars, &mut self.calendar);
    }
}

/// A row that chooses one of a few.
fn combo<T: PartialEq + Clone>(
    ui: &mut Ui,
    look: &Look,
    name: &str,
    choices: &[(T, &str)],
    chosen: &mut T,
) {
    let shown = choices
        .iter()
        .find(|(value, _)| value == chosen)
        .map_or("", |(_, label)| *label);
    row(ui, look, name, |ui| {
        let combo = ui::ComboBox::from_id_salt(name)
            .selected_text(shown)
            .show_ui(ui, |ui| {
                for (value, label) in choices {
                    ui.selectable_value(chosen, value.clone(), *label);
                }
            });
        ui.ctx()
            .accesskit_node_builder(combo.response.id, |node| node.set_label(name));
    });
}
