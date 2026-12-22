//! The day and week views: a column per day, hours down the side.

use std::cell::RefCell;
use std::rc::Rc;

use ndl::gtk::{self, gdk, glib, prelude::*};
use nodalia_gtk as ndl;

use calendario_core::{places, OnDay, Place, SHORTEST};
use nodalix_pim::date::Date;
use nodalix_pim::event::Occurrence;

use crate::i18n::tr;
use crate::month::{chip, Shown};
use crate::window::Ask;

/// The height of an hour.
const HOUR: i32 = 48;
/// The width of the hour labels.
const SIDE: i32 = 52;

fn y_of(minute: u16) -> i32 {
    i32::from(minute) * HOUR / 60
}

/// The view and the scroll over its hours, which the window keeps between redraws.
pub struct Built {
    pub widget: gtk::Widget,
    pub scroll: gtk::ScrolledWindow,
    /// The columns' backgrounds, redrawn as the time passes.
    pub lines: Vec<gtk::DrawingArea>,
}

fn columns() -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    row.set_homogeneous(true);
    row.set_hexpand(true);
    row
}

/// A row starting with a space as wide as the hour labels.
fn beside_hours(row: &gtk::Box) -> gtk::Box {
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let space = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    space.set_size_request(SIDE, -1);
    line.append(&space);
    line.append(row);
    line
}

pub fn build(days: &[Date], shown: &Shown) -> Built {
    let headings = columns();
    let banners = columns();
    let bodies = columns();
    let mut lines = Vec::new();
    for &day in days {
        let heading = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        heading.set_halign(gtk::Align::Center);
        let name = gtk::Label::new(Some(&nodalix_ui::dates::weekday_short(day.weekday())));
        name.add_css_class("dim-label");
        let number = gtk::Label::new(Some(&day.day.to_string()));
        number.add_css_class("calendar-number");
        if day == shown.today {
            number.add_css_class("today");
        }
        heading.append(&name);
        heading.append(&number);
        let button = gtk::Button::new();
        button.set_child(Some(&heading));
        button.add_css_class("flat");
        let act = shown.act.clone();
        button.connect_clicked(move |_| act(Ask::ShowDay(day)));
        headings.append(&button);

        let stack = gtk::Box::new(gtk::Orientation::Vertical, 1);
        stack.set_margin_start(1);
        stack.set_margin_end(1);
        for occurrence in shown
            .occurrences
            .iter()
            .filter(|o| o.is_banner() && o.touches(day))
        {
            stack.append(&chip(occurrence, shown));
        }
        banners.append(&stack);

        let (column, area) = day_column(day, shown);
        bodies.append(&column);
        lines.push(area);
    }

    let hours = gtk::Fixed::new();
    hours.set_size_request(SIDE, 24 * HOUR);
    for hour in 1..24u16 {
        let label = gtk::Label::new(Some(&nodalix_ui::format_time(hour * 60)));
        label.add_css_class("calendar-hours");
        label.add_css_class("dim-label");
        label.add_css_class("numeric");
        hours.put(&label, 8.0, f64::from(y_of(hour * 60) - 9));
    }
    let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    body.append(&hours);
    body.append(&bodies);
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroll.set_vexpand(true);
    scroll.set_child(Some(&body));

    let view = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let top = beside_hours(&headings);
    top.add_css_class("calendar-heading");
    view.append(&top);
    let all_day = beside_hours(&banners);
    all_day.add_css_class("calendar-banners");
    view.append(&all_day);
    view.append(&scroll);
    Built {
        widget: view.upcast(),
        scroll,
        lines,
    }
}

struct Block {
    widget: gtk::Widget,
    from: u16,
    to: u16,
    place: Place,
}

fn day_column(day: Date, shown: &Shown) -> (gtk::Overlay, gtk::DrawingArea) {
    let area = gtk::DrawingArea::new();
    area.set_content_height(24 * HOUR);
    let today = day == shown.today;
    area.set_draw_func(move |area, cr, width, _| {
        let color = area.color();
        let (r, g, b) = (
            f64::from(color.red()),
            f64::from(color.green()),
            f64::from(color.blue()),
        );
        cr.set_source_rgba(r, g, b, 0.12);
        cr.set_line_width(1.0);
        for hour in 0..24 {
            let y = f64::from(y_of(hour * 60)) + 0.5;
            cr.move_to(0.0, y);
            cr.line_to(f64::from(width), y);
        }
        cr.move_to(0.5, 0.0);
        cr.line_to(0.5, f64::from(24 * HOUR));
        // Drawing that fails leaves the column blank, which is all there is to do about it.
        let _ = cr.stroke();
        if today {
            if let Ok(now) = glib::DateTime::now_local() {
                let minute = (now.hour() * 60 + now.minute()) as u16;
                let y = f64::from(y_of(minute));
                cr.set_source_rgb(0.88, 0.11, 0.14);
                cr.set_line_width(2.0);
                cr.move_to(0.0, y);
                cr.line_to(f64::from(width), y);
                let _ = cr.stroke();
                cr.arc(3.0, y, 3.5, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
            }
        }
    });
    let click = gtk::GestureClick::new();
    let act = shown.act.clone();
    click.connect_released(move |_, presses, _, y| {
        if presses == 2 {
            // To the half hour that was clicked.
            let minute = ((y.max(0.0) / f64::from(HOUR) * 2.0) as u16).min(47) * 30;
            act(Ask::New(day, Some(minute)));
        } else {
            act(Ask::Point(day));
        }
    });
    area.add_controller(click);
    area.update_property(&[gtk::accessible::Property::Label(
        &nodalix_ui::dates::long_date(day.month, day.day, day.weekday()),
    )]);

    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&area));
    let timed: Vec<&Occurrence> = shown
        .occurrences
        .iter()
        .filter(|o| !o.is_banner() && o.touches(day))
        .collect();
    let spans: Vec<(u16, u16)> = timed.iter().map(|o| o.minutes(day)).collect();
    let blocks: Vec<Block> = timed
        .iter()
        .zip(places(&spans))
        .zip(&spans)
        .map(|((occurrence, place), &(from, to))| {
            let widget = block(occurrence, shown, to.saturating_sub(from));
            overlay.add_overlay(&widget);
            Block {
                widget: widget.upcast(),
                from,
                to: to.max(from + SHORTEST).min(1440),
                place,
            }
        })
        .collect();
    let blocks = Rc::new(RefCell::new(blocks));
    overlay.connect_get_child_position(move |overlay, widget| {
        let blocks = blocks.borrow();
        let block = blocks.iter().find(|b| b.widget == *widget)?;
        let width = overlay.width();
        let columns = i32::try_from(block.place.columns).unwrap_or(1).max(1);
        let column = i32::try_from(block.place.column).unwrap_or(0);
        let each = (width - 4) / columns;
        Some(gdk::Rectangle::new(
            2 + column * each,
            y_of(block.from),
            each.max(8),
            (y_of(block.to) - y_of(block.from)).max(16),
        ))
    });
    (overlay, area)
}

fn block(occurrence: &Occurrence, shown: &Shown, minutes: u16) -> gtk::Button {
    let title = if occurrence.summary.is_empty() {
        tr("Untitled event").to_string()
    } else {
        occurrence.summary.clone()
    };
    let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
    text.set_valign(gtk::Align::Start);
    let name = gtk::Label::new(Some(&title));
    name.set_xalign(0.0);
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    name.set_width_chars(1);
    text.append(&name);
    let mut details = nodalix_ui::format_time(occurrence.start_minute);
    if !occurrence.location.is_empty() {
        details = format!("{details} · {}", occurrence.location);
    }
    // Short blocks only have room for the title.
    if minutes >= 45 {
        let line = gtk::Label::new(Some(&details));
        line.set_xalign(0.0);
        line.set_ellipsize(gtk::pango::EllipsizeMode::End);
        line.set_width_chars(1);
        line.add_css_class("calendar-time");
        text.append(&line);
    }
    let button = gtk::Button::new();
    button.set_child(Some(&text));
    button.add_css_class("calendar-block");
    button.add_css_class(&(shown.class)(occurrence));
    button.set_overflow(gtk::Overflow::Hidden);
    button.set_tooltip_text(Some(&format!("{title}\n{details}")));
    let (act, occurrence) = (shown.act.clone(), occurrence.clone());
    button.connect_clicked(move |_| act(Ask::Open(Box::new(occurrence.clone()))));
    button
}
