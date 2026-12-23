//! The cards that edit one reminder or one list.

use glib::TimeZone;
use nodalix_base::{dates, format_time, parse_time, COLORS};
use nodalix_nui::calendar::{self, Day};
use nodalix_nui::dialogs::{heading, sheet};
use nodalix_nui::ndl::creator;
use nodalix_nui::theme::Look;
use nodalix_nui::ui::{self, vec2, Align, Align2, Id, Key, Layout, Margin, Ui};
use nodalix_nui::widgets;
use nodalix_pim::date::Date;
use nodalix_pim::eds::Source;
use nodalix_pim::event::Repeat;
use nodalix_pim::task::{Draft, Task};

use crate::i18n::tr;

/// A framed line, or a few, to type in.
fn field(ui: &mut Ui, look: &Look, text: &mut String, name: &str, rows: usize) -> ui::Response {
    let response = creator::field_frame(&look.shared())
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let edit = if rows > 1 {
                ui::TextEdit::multiline(text).desired_rows(rows)
            } else {
                ui::TextEdit::singleline(text)
                    .align(Align2::LEFT_CENTER)
                    .min_size(vec2(0.0, 20.0))
            };
            ui.add(
                edit.frame(ui::Frame::NONE)
                    .margin(Margin::ZERO)
                    .hint_text(name)
                    .desired_width(f32::INFINITY),
            )
        })
        .inner;
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_label(name));
    response
}

/// Enter in the card's main field, or with nothing focused, accepts it.
fn enter(ui: &Ui, main: &ui::Response) -> bool {
    (main.lost_focus() || ui.memory(|m| m.focused().is_none()))
        && ui.input(|i| i.key_pressed(Key::Enter))
}

/// A row of a form: what it is on the left, the control on the right.
fn line(ui: &mut Ui, look: &Look, label: &str, control: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(32.0);
        ui.label(
            ui::RichText::new(label)
                .font(look.regular(13.5))
                .color(look.ink()),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), control);
    });
}

/// The buttons at the foot. Returns (accepted, deleted, cancelled).
fn foot(ui: &mut Ui, look: &Look, accept: &str, ready: bool, delete: bool) -> (bool, bool, bool) {
    let shared = look.shared();
    let (mut yes, mut gone, mut no) = (false, false, false);
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        if delete {
            gone = creator::secondary_button(ui, &shared, tr("Delete"), true).clicked();
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            yes = creator::primary_button(ui, &shared, accept, ready).clicked();
            no = creator::secondary_button(ui, &shared, tr("Cancel"), true).clicked();
        });
    });
    (yes, gone, no)
}

pub enum TaskSheetAnswer {
    /// The reminder as it was, how it should be and the list it should be in.
    Save(Task, Draft, String),
    Delete(Task),
}

pub struct TaskSheet {
    turn: u64,
    task: Task,
    lists: Vec<Source>,
    draft: Draft,
    has_date: bool,
    day: Day,
    has_time: bool,
    minute: u16,
    time: String,
    list: String,
    /// Not drawn yet: the title takes the keyboard when it is.
    fresh: bool,
}

impl TaskSheet {
    pub fn new(turn: u64, task: Task, lists: Vec<Source>, today: Date, zone: &TimeZone) -> Self {
        let draft = task.draft(zone);
        let date = draft.due.unwrap_or(today);
        let minute = draft.due_minute.unwrap_or(9 * 60);
        Self {
            turn,
            has_date: draft.due.is_some(),
            day: (date.year, date.month, date.day),
            has_time: draft.due_minute.is_some(),
            minute,
            time: format_time(minute),
            list: task.list.clone(),
            fresh: true,
            draft,
            lists,
            task,
        }
    }

    fn result(&self) -> Draft {
        let (year, month, day) = self.day;
        let due = if self.has_date {
            Date::new(year, month, day)
        } else {
            None
        };
        Draft {
            title: self.draft.title.trim().to_string(),
            due,
            due_minute: (due.is_some() && self.has_time).then_some(self.minute),
            ..self.draft.clone()
        }
    }

    /// What was decided, and whether to leave.
    pub fn show(&mut self, ctx: &ui::Context, look: &Look) -> (Option<TaskSheetAnswer>, bool) {
        let id = Id::unique(("task", self.turn));
        let mut answer = None;
        let mut cancelled = false;
        let left = sheet(ctx, look, id, 440.0, |ui| {
            heading(ui, look, tr("Reminder"));
            let title = field(ui, look, &mut self.draft.title, tr("Title"), 1);
            if std::mem::take(&mut self.fresh) {
                title.request_focus();
            }
            ui.add_space(6.0);
            field(ui, look, &mut self.draft.notes, tr("Notes"), 3);
            ui.add_space(8.0);
            self.when(ui, look);
            line(ui, look, tr("Flag"), |ui| {
                widgets::switch(ui, look, &mut self.draft.flagged, tr("Flag"));
            });
            self.list_line(ui, look);
            let ready = !self.draft.title.trim().is_empty();
            let entered = enter(ui, &title);
            let (yes, delete, no) = foot(ui, look, tr("Save"), ready, true);
            cancelled = no;
            if delete {
                answer = Some(TaskSheetAnswer::Delete(self.task.clone()));
            } else if ready && (yes || entered) {
                let draft = self.result();
                answer = Some(TaskSheetAnswer::Save(
                    self.task.clone(),
                    draft,
                    self.list.clone(),
                ));
            }
        });
        (answer, left || cancelled)
    }

    fn when(&mut self, ui: &mut Ui, look: &Look) {
        line(ui, look, tr("On a day"), |ui| {
            widgets::switch(ui, look, &mut self.has_date, tr("On a day"));
        });
        if !self.has_date {
            return;
        }
        let (year, month, day) = self.day;
        let shown = dates::short_date((year, i32::from(month), i32::from(day)));
        line(ui, look, tr("Date"), |ui| {
            calendar::date_button(ui, look, &shown, &mut self.day);
        });
        line(ui, look, tr("At a time"), |ui| {
            widgets::switch(ui, look, &mut self.has_time, tr("At a time"));
        });
        if self.has_time {
            line(ui, look, tr("Time"), |ui| {
                let readable = parse_time(&self.time);
                let mut edit = ui::TextEdit::singleline(&mut self.time)
                    .desired_width(56.0)
                    .align(Align2::CENTER_CENTER);
                if readable.is_none() {
                    edit = edit.text_color(look.color(look.palette.status_danger_fg));
                }
                let response = ui.add(edit);
                ui.ctx()
                    .accesskit_node_builder(response.id, |node| node.set_label(tr("Time")));
                // What cannot be read leaves the last good time.
                if let Some(minute) = parse_time(&self.time) {
                    self.minute = minute;
                }
                if response.lost_focus() {
                    self.time = format_time(self.minute);
                }
            });
        }
        let mut choices = vec![
            (Repeat::Never, tr("Never")),
            (Repeat::Daily, tr("Every day")),
            (Repeat::Weekly, tr("Every week")),
            (Repeat::Monthly, tr("Every month")),
            (Repeat::Yearly, tr("Every year")),
        ];
        if let custom @ Repeat::Custom(_) = &self.task.draft(&TimeZone::utc()).repeat {
            choices.push((custom.clone(), tr("Custom")));
        }
        let shown = choices
            .iter()
            .find(|(r, _)| *r == self.draft.repeat)
            .map_or("", |(_, name)| *name);
        line(ui, look, tr("Repeats"), |ui| {
            let combo = ui::ComboBox::from_id_salt("repeat")
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    for (repeat, name) in &choices {
                        ui.selectable_value(&mut self.draft.repeat, repeat.clone(), *name);
                    }
                });
            ui.ctx()
                .accesskit_node_builder(combo.response.id, |node| node.set_label(tr("Repeats")));
        });
    }

    fn list_line(&mut self, ui: &mut Ui, look: &Look) {
        let shown = self
            .lists
            .iter()
            .find(|l| l.uid == self.list)
            .map(|l| l.name.clone())
            .unwrap_or_default();
        line(ui, look, tr("List"), |ui| {
            let combo = ui::ComboBox::from_id_salt("list")
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    for list in &self.lists {
                        ui.selectable_value(&mut self.list, list.uid.clone(), &list.name);
                    }
                });
            ui.ctx()
                .accesskit_node_builder(combo.response.id, |node| node.set_label(tr("List")));
        });
    }
}

pub enum ListSheetAnswer {
    New(String, String),
    Edit(Source, String, String),
}

pub struct ListSheet {
    turn: u64,
    /// The list being changed; `None` for a new one.
    list: Option<Source>,
    name: String,
    color: String,
    /// Not drawn yet: the name takes the keyboard when it is.
    fresh: bool,
}

impl ListSheet {
    pub fn new(turn: u64, list: Option<Source>) -> Self {
        let (name, color) = list.as_ref().map_or_else(
            || (String::new(), COLORS[0].to_string()),
            |l| (l.name.clone(), l.color.clone()),
        );
        Self {
            turn,
            list,
            name,
            color,
            fresh: true,
        }
    }

    pub fn show(&mut self, ctx: &ui::Context, look: &Look) -> (Option<ListSheetAnswer>, bool) {
        let id = Id::unique(("list", self.turn));
        let mut answer = None;
        let mut cancelled = false;
        let left = sheet(ctx, look, id, 380.0, |ui| {
            let (title, accept) = if self.list.is_some() {
                (tr("Edit list"), tr("Save"))
            } else {
                (tr("New list"), tr("Create"))
            };
            heading(ui, look, title);
            let name = field(ui, look, &mut self.name, tr("Name"), 1);
            if std::mem::take(&mut self.fresh) {
                name.request_focus();
            }
            ui.add_space(10.0);
            widgets::swatches(ui, look, COLORS, &mut self.color);
            let ready = !self.name.trim().is_empty();
            let entered = enter(ui, &name);
            let (yes, _, no) = foot(ui, look, accept, ready, false);
            cancelled = no;
            if ready && (yes || entered) {
                let (name, color) = (self.name.trim().to_string(), self.color.clone());
                answer = Some(match &self.list {
                    Some(list) => ListSheetAnswer::Edit(list.clone(), name, color),
                    None => ListSheetAnswer::New(name, color),
                });
            }
        });
        (answer, left || cancelled)
    }
}
