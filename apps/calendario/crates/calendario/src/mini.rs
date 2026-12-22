//! The small month in the sidebar, to jump to a day.

use std::rc::Rc;

use ndl::gtk::{self, prelude::*};
use nodalia_gtk as ndl;

use calendario_core::month_grid;
use nodalix_pim::date::Date;

use crate::i18n::tr;

/// `month` is the month shown, `chosen` the day the window is on, and `picked` is called with the
/// day clicked (or the same day a month away, from the arrows).
pub fn build(
    chosen: Date,
    today: Date,
    first_weekday: u8,
    picked: Rc<dyn Fn(Date)>,
) -> gtk::Widget {
    let grid = gtk::Grid::new();
    grid.add_css_class("calendar-mini");
    grid.set_column_homogeneous(true);
    let title = gtk::Label::new(Some(&format!(
        "{} {}",
        nodalix_ui::dates::month_name(chosen.month),
        chosen.year
    )));
    title.add_css_class("heading");
    title.set_xalign(0.0);
    grid.attach(&title, 0, 0, 5, 1);
    for (column, months, icon, name) in [
        (5, -1, "go-previous-symbolic", tr("Previous month")),
        (6, 1, "go-next-symbolic", tr("Next month")),
    ] {
        let button = nodalix_ui::icon_button(icon, name);
        button.add_css_class("flat");
        let picked = picked.clone();
        button.connect_clicked(move |_| picked(chosen.plus_months(months)));
        grid.attach(&button, column, 0, 1, 1);
    }
    for n in 0..7u8 {
        let name: String = nodalix_ui::dates::weekday_short((first_weekday + n) % 7)
            .chars()
            .take(2)
            .collect();
        let label = gtk::Label::new(Some(&name));
        label.add_css_class("dim-label");
        label.add_css_class("caption");
        grid.attach(&label, i32::from(n), 1, 1, 1);
    }
    for (index, day) in month_grid(chosen, first_weekday).into_iter().enumerate() {
        let button = gtk::Button::with_label(&day.day.to_string());
        button.add_css_class("flat");
        if day.month != chosen.month {
            button.add_css_class("outside");
        }
        if day == today {
            button.add_css_class("today");
        } else if day == chosen {
            button.add_css_class("chosen");
        }
        button.update_property(&[gtk::accessible::Property::Label(
            &nodalix_ui::dates::long_date(day.month, day.day, day.weekday()),
        )]);
        let picked = picked.clone();
        button.connect_clicked(move |_| picked(day));
        grid.attach(&button, (index % 7) as i32, (index / 7) as i32 + 2, 1, 1);
    }
    grid.upcast()
}
