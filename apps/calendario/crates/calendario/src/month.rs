//! The month view: six weeks of days with what happens on each.

use ndl::gtk::{self, prelude::*};
use nodalia_gtk as ndl;

use calendario_core::{month_grid, OnDay};
use nodalix_pim::date::Date;
use nodalix_pim::event::Occurrence;

use crate::i18n::tr;
use crate::window::{Act, Ask};

/// Events written on a day before the rest are counted.
const CHIPS: usize = 3;

/// What the views draw from.
pub struct Shown<'a> {
    pub occurrences: &'a [Occurrence],
    pub today: Date,
    pub selected: Date,
    /// The calendar's colour class for an occurrence.
    pub class: &'a dyn Fn(&Occurrence) -> String,
    pub act: Act,
}

/// One event as a line: in a tinted bar if it lasts, else with its time.
pub fn chip(occurrence: &Occurrence, shown: &Shown) -> gtk::Button {
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let title = if occurrence.summary.is_empty() {
        tr("Untitled event").to_string()
    } else {
        occurrence.summary.clone()
    };
    let button = gtk::Button::new();
    button.add_css_class("calendar-chip");
    if occurrence.is_banner() {
        button.add_css_class(&(shown.class)(occurrence));
    } else {
        let bar = gtk::Box::new(gtk::Orientation::Vertical, 0);
        bar.add_css_class(&format!("{}-bar", (shown.class)(occurrence)));
        bar.set_size_request(3, -1);
        line.append(&bar);
        let time = gtk::Label::new(Some(&nodalix_ui::format_time(occurrence.start_minute)));
        time.add_css_class("calendar-time");
        time.add_css_class("numeric");
        line.append(&time);
    }
    let label = gtk::Label::new(Some(&title));
    label.set_xalign(0.0);
    label.set_hexpand(true);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.set_width_chars(1);
    line.append(&label);
    button.set_child(Some(&line));
    button.set_tooltip_text(Some(&title));
    let (act, occurrence) = (shown.act.clone(), occurrence.clone());
    button.connect_clicked(move |_| act(Ask::Open(Box::new(occurrence.clone()))));
    button
}

/// The month holding `month`, with weeks starting on `first_weekday`.
pub fn build(month: Date, first_weekday: u8, shown: &Shown) -> gtk::Widget {
    let grid = gtk::Grid::new();
    grid.set_column_homogeneous(true);
    for n in 0..7 {
        let name = gtk::Label::new(Some(&nodalix_ui::dates::weekday_short(
            (first_weekday + n) % 7,
        )));
        name.add_css_class("calendar-weekday");
        name.set_xalign(1.0);
        grid.attach(&name, i32::from(n), 0, 1, 1);
    }
    for (index, day) in month_grid(month, first_weekday).into_iter().enumerate() {
        let cell = gtk::Box::new(gtk::Orientation::Vertical, 1);
        cell.add_css_class("calendar-day");
        cell.set_vexpand(true);
        cell.set_hexpand(true);
        if day.month != month.month {
            cell.add_css_class("outside");
        }
        if day == shown.selected {
            cell.add_css_class("selected");
        }
        let number = gtk::Label::new(Some(&day.day.to_string()));
        number.add_css_class("calendar-number");
        number.set_halign(gtk::Align::End);
        if day == shown.today {
            number.add_css_class("today");
        }
        cell.append(&number);
        let on_day: Vec<&Occurrence> = shown
            .occurrences
            .iter()
            .filter(|o| o.touches(day))
            .collect();
        // Keep a line for the count when they do not all fit.
        let room = if on_day.len() > CHIPS + 1 {
            CHIPS
        } else {
            CHIPS + 1
        };
        for occurrence in on_day.iter().take(room) {
            cell.append(&chip(occurrence, shown));
        }
        if on_day.len() > room {
            let more = gtk::Label::new(Some(&format!("+{} {}", on_day.len() - room, tr("more"))));
            more.add_css_class("calendar-more");
            more.set_xalign(0.0);
            cell.append(&more);
        }
        let click = gtk::GestureClick::new();
        let act = shown.act.clone();
        click.connect_released(move |_, presses, _, _| {
            if presses == 2 {
                act(Ask::New(day, None));
            } else {
                act(Ask::Select(day));
            }
        });
        cell.add_controller(click);
        cell.update_property(&[gtk::accessible::Property::Label(
            &nodalix_ui::dates::long_date(day.month, day.day, day.weekday()),
        )]);
        grid.attach(&cell, (index % 7) as i32, (index / 7) as i32 + 1, 1, 1);
    }
    grid.upcast()
}
