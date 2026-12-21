//! The dialog that edits one event.

use std::cell::Cell;
use std::rc::Rc;

use ndl::gtk::{self, prelude::*};
use nodalia_gtk as ndl;
use nodalix_pim::date::Date;
use nodalix_pim::eds::Source;
use nodalix_pim::event::{Draft, Repeat};
use nodalix_ui::Words;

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

fn tuple(date: Date) -> (i32, i32, i32) {
    (date.year, i32::from(date.month), i32::from(date.day))
}

fn date_of((year, month, day): (i32, i32, i32), or: Date) -> Date {
    Date::new(year, month as u8, day as u8).unwrap_or(or)
}

fn shown(date: (i32, i32, i32)) -> String {
    nodalix_ui::dates::short_date(date)
}

/// A date button and a time entry on one line.
fn moment(
    date: Rc<Cell<(i32, i32, i32)>>,
    minute: Rc<Cell<u16>>,
) -> (gtk::Box, gtk::MenuButton, gtk::Entry) {
    let button = nodalix_ui::date_button(date.get(), shown, {
        let date = date.clone();
        move |d| date.set(d)
    });
    let time = nodalix_ui::time_entry(minute.get(), move |m| minute.set(m));
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    line.append(&button);
    line.append(&time);
    (line, button, time)
}

pub fn edit(
    parent: &impl IsA<gtk::Widget>,
    draft: &Draft,
    calendar: &str,
    calendars: &[Source],
    existing: bool,
    answered: impl Fn(Answer) + 'static,
) {
    let answered = Rc::new(answered);
    let form = nodalix_ui::form(
        tr(if existing { "Event" } else { "New event" }),
        440,
        &Words {
            delete: tr("Delete"),
            cancel: tr("Cancel"),
            save: tr(if existing { "Save" } else { "Add" }),
        },
    );
    let title = form.entry(tr("Title"), &draft.summary);
    let heading = title.clone();
    let location = form.entry(tr("Location"), &draft.location);

    let all_day = gtk::Switch::new();
    all_day.set_active(draft.all_day);
    form.row(tr("All day"), &all_day);
    let start = Rc::new(Cell::new(tuple(draft.start)));
    let start_minute = Rc::new(Cell::new(draft.start_minute));
    let end = Rc::new(Cell::new(tuple(draft.end)));
    let end_minute = Rc::new(Cell::new(draft.end_minute));
    let (line, start_button, start_time) = moment(start.clone(), start_minute.clone());
    form.row(tr("Starts"), &line);
    let (line, end_button, end_time) = moment(end.clone(), end_minute.clone());
    form.row(tr("Ends"), &line);
    let hide_times = {
        let (all_day, start_time, end_time) =
            (all_day.clone(), start_time.clone(), end_time.clone());
        move || {
            start_time.set_visible(!all_day.is_active());
            end_time.set_visible(!all_day.is_active());
        }
    };
    hide_times();
    all_day.connect_active_notify(move |_| hide_times());

    // Moving the start moves the end with it, keeping how long the event is.
    if let Some(popover) = start_button.popover() {
        let (start, end) = (start.clone(), end.clone());
        let previous = Cell::new(draft.start);
        let first = draft.start;
        popover.connect_closed(move |_| {
            let new = date_of(start.get(), first);
            let moved = new.number() - previous.replace(new).number();
            let new_end = date_of(end.get(), first).plus_days(moved);
            end.set(tuple(new_end));
            end_button.set_label(&shown(tuple(new_end)));
        });
    }
    {
        let previous = Cell::new(draft.start_minute);
        let (end_minute, end_time) = (end_minute.clone(), end_time.clone());
        start_time.connect_changed(move |entry| {
            let Some(new) = nodalix_ui::parse_time(&entry.text()) else {
                return;
            };
            let moved = i32::from(new) - i32::from(previous.replace(new));
            let ends = (i32::from(end_minute.get()) + moved).clamp(0, 1439) as u16;
            end_time.set_text(&nodalix_ui::format_time(ends));
        });
    }

    let custom = matches!(draft.repeat, Repeat::Custom(_));
    let mut choices = vec![
        tr("Never"),
        tr("Every day"),
        tr("Every week"),
        tr("Every month"),
        tr("Every year"),
    ];
    if custom {
        choices.push(tr("Custom"));
    }
    let repeat = gtk::DropDown::from_strings(&choices);
    repeat.set_selected(match draft.repeat {
        Repeat::Never => 0,
        Repeat::Daily => 1,
        Repeat::Weekly => 2,
        Repeat::Monthly => 3,
        Repeat::Yearly => 4,
        Repeat::Custom(_) => 5,
    });
    form.row(tr("Repeats"), &repeat);

    let mut alarms: Vec<(Option<u32>, String)> = ALARMS
        .iter()
        .map(|(m, label)| (*m, tr(label).to_string()))
        .collect();
    if !alarms.iter().any(|(m, _)| *m == draft.alarm) {
        let minutes = draft.alarm.unwrap_or(0);
        alarms.push((draft.alarm, format!("{minutes} {}", tr("minutes before"))));
    }
    let labels: Vec<&str> = alarms.iter().map(|(_, l)| l.as_str()).collect();
    let alarm = gtk::DropDown::from_strings(&labels);
    let selected = alarms.iter().position(|(m, _)| *m == draft.alarm);
    alarm.set_selected(selected.unwrap_or(0) as u32);
    form.row(tr("Alert"), &alarm);

    let names: Vec<&str> = calendars.iter().map(|c| c.name.as_str()).collect();
    let picker = gtk::DropDown::from_strings(&names);
    let selected = calendars.iter().position(|c| c.uid == calendar);
    picker.set_selected(selected.unwrap_or(0) as u32);
    form.row(tr("Calendar"), &picker);
    let notes = form.notes(tr("Notes"), &draft.notes);

    form.delete.set_visible(existing);
    form.delete.connect_clicked({
        let (dialog, answered) = (form.dialog.downgrade(), answered.clone());
        move |_| {
            if let Some(dialog) = dialog.upgrade() {
                dialog.close();
            }
            answered(Answer::Delete);
        }
    });
    let uids: Vec<String> = calendars.iter().map(|c| c.uid.clone()).collect();
    let before = draft.clone();
    let was_in = calendar.to_string();
    let dialog = form.dialog.downgrade();
    form.save.connect_clicked(move |_| {
        let mut draft = Draft {
            summary: title.text().trim().to_string(),
            location: location.text().trim().to_string(),
            notes: notes(),
            all_day: all_day.is_active(),
            start: date_of(start.get(), before.start),
            start_minute: start_minute.get(),
            end: date_of(end.get(), before.end),
            end_minute: end_minute.get(),
            repeat: match repeat.selected() {
                0 => Repeat::Never,
                1 => Repeat::Daily,
                2 => Repeat::Weekly,
                3 => Repeat::Monthly,
                4 => Repeat::Yearly,
                _ => before.repeat.clone(),
            },
            alarm: alarms
                .get(alarm.selected() as usize)
                .map_or(before.alarm, |(m, _)| *m),
        };
        draft.tidy();
        if draft.summary.is_empty() {
            draft.summary = tr("Untitled event").to_string();
        }
        let calendar = uids
            .get(picker.selected() as usize)
            .cloned()
            .unwrap_or_else(|| was_in.clone());
        if let Some(dialog) = dialog.upgrade() {
            dialog.close();
        }
        answered(Answer::Save(draft, calendar));
    });
    form.present(parent);
    if !existing {
        heading.grab_focus();
    }
}
