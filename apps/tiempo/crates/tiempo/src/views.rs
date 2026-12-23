//! The page of one place's forecast.

use ndl::gtk::{self, glib, prelude::*};
use nodalia_gtk as ndl;
use tiempo_core::units::{compass, Units};
use tiempo_core::{sky, Day, Forecast, Hour, Look, Precipitation, Sky, Sun};

use crate::i18n::tr;

pub const WINDS: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];

pub fn sky_name(sky: Sky) -> &'static str {
    match sky {
        Sky::Clear => tr("Clear"),
        Sky::Fair => tr("Mostly clear"),
        Sky::PartlyCloudy => tr("Partly cloudy"),
        Sky::Cloudy => tr("Cloudy"),
        Sky::Fog => tr("Fog"),
        Sky::LightRain => tr("Light rain"),
        Sky::Rain => tr("Rain"),
        Sky::HeavyRain => tr("Heavy rain"),
        Sky::Sleet => tr("Sleet"),
        Sky::Snow => tr("Snow"),
        Sky::Thunder => tr("Thunderstorm"),
        Sky::Unknown => "",
    }
}

pub fn picture(look: Look, size: i32) -> gtk::Image {
    let image = gtk::Image::from_icon_name(look.icon());
    image.set_pixel_size(size);
    if matches!(look.sky, Sky::Clear | Sky::Fair) && !look.night {
        image.add_css_class("weather-sun");
    }
    image.set_tooltip_text(Some(sky_name(look.sky)));
    image.update_property(&[gtk::accessible::Property::Label(sky_name(look.sky))]);
    image
}

/// `HH:MM` of `time` as a clock in `zone` shows it.
pub fn clock(time: i64, zone: &glib::TimeZone) -> String {
    glib::DateTime::from_unix_utc(time)
        .and_then(|d| d.to_timezone(zone))
        .and_then(|d| d.format("%H:%M"))
        .map_or_else(|_| String::new(), |s| s.to_string())
}

/// Everything shown for one place.
pub struct Page<'a> {
    pub forecast: &'a Forecast,
    pub sun: Option<Sun>,
    pub zone: &'a glib::TimeZone,
    pub units: Units,
    pub stale: bool,
    pub now: i64,
}

fn label(text: &str, classes: &[&str]) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    for class in classes {
        label.add_css_class(class);
    }
    label
}

fn card(heading: &str, body: &impl IsA<gtk::Widget>) -> gtk::Box {
    let card = gtk::Box::new(gtk::Orientation::Vertical, 8);
    card.add_css_class("weather-card");
    card.append(&label(heading, &["caption-heading", "weather-secondary"]));
    card.append(body);
    card
}

impl Page<'_> {
    /// Adds the page to `into`; says nothing if the forecast is all in the past.
    pub fn build(&self, into: &gtk::Box) {
        let Some(now) = self.forecast.now(self.now) else {
            return;
        };
        if self.stale {
            let warning = label(
                tr("No connection: this is the forecast from before."),
                &["weather-stale"],
            );
            warning.set_wrap(true);
            into.append(&warning);
        }
        let days = self.forecast.days(self.zone, self.now);

        let look = sky(now.symbol());
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 20);
        top.set_halign(gtk::Align::Center);
        top.append(&picture(look, 96));
        let words = gtk::Box::new(gtk::Orientation::Vertical, 2);
        words.append(&label(
            &self.units.degrees(now.temperature),
            &["weather-now-temperature"],
        ));
        words.append(&label(sky_name(look.sky), &["title-4"]));
        if let Some(today) = days.first() {
            words.append(&label(
                &format!(
                    "{} {}   {} {}",
                    tr("High"),
                    self.units.degrees(today.high),
                    tr("Low"),
                    self.units.degrees(today.low)
                ),
                &["weather-secondary"],
            ));
        }
        top.append(&words);
        into.append(&top);
        if let Some(headline) = self.headline() {
            let headline = gtk::Label::new(Some(&headline));
            headline.add_css_class("title-4");
            headline.add_css_class("weather-rain");
            headline.set_wrap(true);
            into.append(&headline);
        }

        into.append(&card(
            tr("Next hours"),
            &self.hours(&self.forecast.hours(self.now, 24), true),
        ));
        into.append(&card(tr("Coming days"), &self.days(&days)));
        into.append(&self.details(days.first()));
    }

    /// "Rain from 17:00", when rain or snow is coming, going or staying.
    fn headline(&self) -> Option<String> {
        let after = |words: &str, time| format!("{words} {}", clock(time, self.zone));
        Some(match self.forecast.precipitation(self.now)? {
            Precipitation::Starting { time, snow: false } => after(tr("Rain from"), time),
            Precipitation::Starting { time, snow: true } => after(tr("Snow from"), time),
            Precipitation::Stopping { time, snow: false } => after(tr("Rain until"), time),
            Precipitation::Stopping { time, snow: true } => after(tr("Snow until"), time),
            Precipitation::Lasting { snow: false } => tr("Rain for the next hours").to_string(),
            Precipitation::Lasting { snow: true } => tr("Snow for the next hours").to_string(),
        })
    }

    fn hours(&self, hours: &[Hour], first_is_now: bool) -> gtk::ScrolledWindow {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 18);
        for (index, hour) in hours.iter().enumerate() {
            let column = gtk::Box::new(gtk::Orientation::Vertical, 6);
            let when = if index == 0 && first_is_now {
                tr("Now").to_string()
            } else {
                clock(hour.time, self.zone)
            };
            let time = gtk::Label::new(Some(&when));
            time.add_css_class("weather-secondary");
            column.append(&time);
            column.append(&picture(sky(&hour.symbol), 24));
            column.append(&gtk::Label::new(Some(
                &self.units.degrees(hour.temperature),
            )));
            let chance = hour
                .chance
                .filter(|c| *c >= 10.0)
                .map_or_else(String::new, |c| format!("{c:.0} %"));
            let chance = gtk::Label::new(Some(&chance));
            chance.add_css_class("caption");
            chance.add_css_class("weather-rain");
            column.append(&chance);
            row.append(&column);
        }
        let scroll = gtk::ScrolledWindow::new();
        scroll.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Never);
        scroll.set_child(Some(&row));
        scroll
    }

    fn days(&self, days: &[Day]) -> gtk::ListBox {
        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::None);
        let coldest = days.iter().map(|d| d.low).fold(f64::MAX, f64::min);
        let warmest = days.iter().map(|d| d.high).fold(f64::MIN, f64::max);
        let names = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        let lows = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        let highs = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        for (index, day) in days.iter().enumerate() {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            let name = if index == 0 {
                tr("Today").to_string()
            } else {
                let weekday = u8::try_from(day.weekday).unwrap_or_default();
                format!("{} {}", nodalix_ui::dates::weekday_short(weekday), day.day)
            };
            let name = label(&name, &[]);
            names.add_widget(&name);
            row.append(&name);
            // Days are read by their daytime sky, whatever MET calls it.
            let mut look = sky(&day.symbol);
            look.night = false;
            row.append(&picture(look, 20));
            let chance = day
                .chance
                .filter(|c| *c >= 10.0)
                .map_or_else(String::new, |c| format!("{c:.0} %"));
            let chance = label(&chance, &["caption", "weather-rain"]);
            chance.set_width_chars(5);
            row.append(&chance);
            let low = gtk::Label::new(Some(&self.units.degrees(day.low)));
            low.set_xalign(1.0);
            low.add_css_class("weather-secondary");
            lows.add_widget(&low);
            row.append(&low);
            row.append(&range_bar(day.low, day.high, coldest, warmest));
            let high = gtk::Label::new(Some(&self.units.degrees(day.high)));
            high.set_xalign(1.0);
            highs.add_widget(&high);
            row.append(&high);

            // A day opens to show its own hours.
            let inside = gtk::Revealer::new();
            inside.set_transition_type(gtk::RevealerTransitionType::SlideDown);
            inside.set_transition_duration(160);
            let hours = self.forecast.hours_of(self.zone, day, self.now);
            if !hours.is_empty() {
                let strip = self.hours(&hours, index == 0);
                strip.set_margin_top(10);
                inside.set_child(Some(&strip));
            }
            let both = gtk::Box::new(gtk::Orientation::Vertical, 0);
            both.append(&row);
            both.append(&inside);
            let item = gtk::ListBoxRow::new();
            item.set_activatable(!hours.is_empty());
            item.set_child(Some(&both));
            list.append(&item);
        }
        list.connect_row_activated(|_, row| {
            let inside = row
                .child()
                .and_then(|both| both.last_child())
                .and_downcast::<gtk::Revealer>();
            if let Some(inside) = inside {
                inside.set_reveal_child(!inside.reveals_child());
            }
        });
        list
    }

    fn details(&self, today: Option<&Day>) -> gtk::FlowBox {
        let grid = gtk::FlowBox::new();
        grid.set_selection_mode(gtk::SelectionMode::None);
        grid.set_min_children_per_line(2);
        grid.set_max_children_per_line(4);
        grid.set_homogeneous(true);
        grid.set_row_spacing(8);
        grid.set_column_spacing(8);
        let add = |heading: &str, value: String, note: String| {
            let body = gtk::Box::new(gtk::Orientation::Vertical, 2);
            body.append(&label(&value, &["title-3"]));
            body.append(&label(&note, &["weather-secondary"]));
            let card = card(heading, &body);
            grid.insert(&card, -1);
        };
        let Some(now) = self.forecast.now(self.now) else {
            return grid;
        };
        add(
            tr("Feels like"),
            self.units.degrees(now.feels_like()),
            String::new(),
        );
        if let Some(wind) = now.wind {
            let mut note = now
                .wind_from
                .map_or_else(String::new, |d| tr(WINDS[compass(d)]).to_string());
            if let Some(gust) = now.gust {
                note = format!("{note}  {} {}", tr("Gusts"), self.units.speed(gust));
            }
            add(tr("Wind"), self.units.speed(wind), note.trim().to_string());
        }
        if let Some(today) = today {
            add(
                tr("Rain today"),
                // Spanish writes decimals with a comma.
                if nodalix_ui::spanish() {
                    self.units.depth(today.rain).replace('.', ",")
                } else {
                    self.units.depth(today.rain)
                },
                String::new(),
            );
        }
        if let Some(humidity) = now.humidity {
            let note = now.dew_point.map_or_else(String::new, |d| {
                format!("{} {}", tr("Dew point"), self.units.degrees(d))
            });
            add(tr("Humidity"), format!("{humidity:.0} %"), note);
        }
        if let Some(pressure) = now.pressure {
            add(tr("Pressure"), format!("{pressure:.0} hPa"), String::new());
        }
        if let Some(uv) = now.uv {
            add(
                tr("UV index"),
                format!("{uv:.0}"),
                tr("With clear sky").to_string(),
            );
        }
        let at = |time: Option<i64>| time.map_or_else(|| "—".into(), |t| clock(t, self.zone));
        if let Some(sun) = self.sun {
            add(tr("Sunrise"), at(sun.rise), String::new());
            add(tr("Sunset"), at(sun.set), String::new());
        }
        grid
    }
}

/// A day's temperatures as a stretch of the whole week's.
fn range_bar(low: f64, high: f64, coldest: f64, warmest: f64) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_content_height(6);
    area.set_content_width(80);
    area.set_hexpand(true);
    area.set_valign(gtk::Align::Center);
    area.add_css_class("weather-bar");
    let span = (warmest - coldest).max(1.0);
    let (from, to) = ((low - coldest) / span, (high - coldest) / span);
    area.set_draw_func(move |area, cr, width, height| {
        let colour = area.color();
        let (width, height) = (f64::from(width), f64::from(height));
        let radius = height / 2.0;
        cr.set_line_width(height);
        cr.set_line_cap(gtk::cairo::LineCap::Round);
        let along = |part: f64| radius + part * (width - height);
        let channel = |v: f32| f64::from(v);
        cr.set_source_rgba(
            channel(colour.red()),
            channel(colour.green()),
            channel(colour.blue()),
            0.15,
        );
        cr.move_to(radius, radius);
        cr.line_to(width - radius, radius);
        // A bar that cannot be drawn is just not there.
        let _ = cr.stroke();
        cr.set_source_rgba(
            channel(colour.red()),
            channel(colour.green()),
            channel(colour.blue()),
            1.0,
        );
        cr.move_to(along(from), radius);
        cr.line_to(along(to), radius);
        let _ = cr.stroke();
    });
    area
}
