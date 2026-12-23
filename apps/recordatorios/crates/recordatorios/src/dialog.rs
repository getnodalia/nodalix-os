//! The dialog that edits one reminder.

use std::cell::Cell;
use std::rc::Rc;

use ndl::gtk::{self, prelude::*};
use nodalia_gtk as ndl;
use nodalix_pim::date::Date;
use nodalix_pim::eds::Source;
use nodalix_pim::event::Repeat;
use nodalix_pim::task::Draft;
use nodalix_ui::Words;

use crate::i18n::tr;

/// What the person decided.
pub enum Answer {
    /// The reminder as edited, and the list it should be in.
    Save(Draft, String),
    Delete,
}

fn shown((year, month, day): (i32, i32, i32)) -> String {
    nodalix_ui::dates::short_date((year, month, day))
}

pub fn edit(
    parent: &impl IsA<gtk::Widget>,
    draft: &Draft,
    list: &str,
    lists: &[Source],
    today: Date,
    answered: impl Fn(Answer) + 'static,
) {
    let answered = Rc::new(answered);
    let form = nodalix_ui::form(
        tr("Reminder"),
        420,
        &Words {
            delete: tr("Delete"),
            cancel: tr("Cancel"),
            save: tr("Save"),
        },
    );
    let title = form.entry(tr("Title"), &draft.title);
    let notes = form.notes(tr("Notes"), &draft.notes);

    let date = draft.due.unwrap_or(today);
    let chosen = Rc::new(Cell::new((
        date.year,
        i32::from(date.month),
        i32::from(date.day),
    )));
    let has_date = gtk::Switch::new();
    has_date.set_active(draft.due.is_some());
    form.row(tr("On a day"), &has_date);
    let date_button = nodalix_ui::date_button(chosen.get(), shown, {
        let chosen = chosen.clone();
        move |d| chosen.set(d)
    });
    let date_row = form.row(tr("Date"), &date_button);

    let has_time = gtk::Switch::new();
    has_time.set_active(draft.due_minute.is_some());
    let time_switch_row = form.row(tr("At a time"), &has_time);
    let minute = Rc::new(Cell::new(draft.due_minute.unwrap_or(9 * 60)));
    let time = nodalix_ui::time_entry(minute.get(), {
        let minute = minute.clone();
        move |m| minute.set(m)
    });
    let time_row = form.row(tr("Time"), &time);

    let mut choices = vec![
        tr("Never"),
        tr("Every day"),
        tr("Every week"),
        tr("Every month"),
        tr("Every year"),
    ];
    if matches!(draft.repeat, Repeat::Custom(_)) {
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
    let repeat_row = form.row(tr("Repeats"), &repeat);
    let custom = draft.repeat.clone();

    let refresh = {
        let (has_date, has_time) = (has_date.clone(), has_time.clone());
        move || {
            repeat_row.set_visible(has_date.is_active());
            date_row.set_visible(has_date.is_active());
            time_switch_row.set_visible(has_date.is_active());
            time_row.set_visible(has_date.is_active() && has_time.is_active());
        }
    };
    refresh();
    has_date.connect_active_notify({
        let refresh = refresh.clone();
        move |_| refresh()
    });
    has_time.connect_active_notify(move |_| refresh());

    let flag = gtk::Switch::new();
    flag.set_active(draft.flagged);
    form.row(tr("Flagged"), &flag);

    let names: Vec<&str> = lists.iter().map(|l| l.name.as_str()).collect();
    let picker = gtk::DropDown::from_strings(&names);
    let selected = lists.iter().position(|l| l.uid == list).unwrap_or(0);
    picker.set_selected(selected as u32);
    form.row(tr("List"), &picker);

    form.delete.set_visible(true);
    let dialog: ndl::Dialog = form.dialog.clone();
    form.delete.connect_clicked({
        let (dialog, answered) = (dialog.downgrade(), answered.clone());
        move |_| {
            answered(Answer::Delete);
            if let Some(dialog) = dialog.upgrade() {
                dialog.close();
            }
        }
    });
    let uids: Vec<String> = lists.iter().map(|l| l.uid.clone()).collect();
    let before = list.to_string();
    let dialog = dialog.downgrade();
    form.save.connect_clicked(move |_| {
        let title = title.text().trim().to_string();
        if title.is_empty() {
            return;
        }
        let due = has_date.is_active().then(|| {
            let (year, month, day) = chosen.get();
            Date::new(year, month as u8, day as u8).unwrap_or(today)
        });
        let draft = Draft {
            title,
            notes: notes(),
            due,
            due_minute: (due.is_some() && has_time.is_active()).then(|| minute.get()),
            flagged: flag.is_active(),
            repeat: match repeat.selected() {
                1 => Repeat::Daily,
                2 => Repeat::Weekly,
                3 => Repeat::Monthly,
                4 => Repeat::Yearly,
                5 => custom.clone(),
                _ => Repeat::Never,
            },
        };
        let list = uids
            .get(picker.selected() as usize)
            .cloned()
            .unwrap_or_else(|| before.clone());
        answered(Answer::Save(draft, list));
        if let Some(dialog) = dialog.upgrade() {
            dialog.close();
        }
    });
    form.present(parent);
}
