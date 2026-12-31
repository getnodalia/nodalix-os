//! The page of one place's forecast.

use nodalix_base::dates;
use nodalix_nui::theme::{self, Look};
use nodalix_nui::ui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, Id, Rect, Role, Sense, Stroke, Ui, UiBuilder,
    WidgetInfo,
};
use tiempo_core::units::{compass, Units};
use tiempo_core::{sky, Day, Forecast, Hour, Precipitation, Sun};

use crate::i18n::tr;
use crate::picture::{self, sky_name};

pub const WINDS: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];

/// The page is no wider than this.
const WIDEST: f32 = 700.0;
const HOUR_WIDTH: f32 = 58.0;
const HOURS_HEIGHT: f32 = 96.0;
const DAY_HEIGHT: f32 = 42.0;

/// `HH:MM` of `time` as a clock in `zone` shows it.
pub fn clock(time: i64, zone: &glib::TimeZone) -> String {
    glib::DateTime::from_unix_utc(time)
        .and_then(|d| d.to_timezone(zone))
        .and_then(|d| d.format("%H:%M"))
        .map_or_else(|_| String::new(), |s| s.to_string())
}

/// The rain's chance as it is written, when it is worth writing.
fn chance(value: Option<f64>) -> Option<String> {
    value.filter(|c| *c >= 10.0).map(|c| format!("{c:.0} %"))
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

fn card<R>(ui: &mut Ui, look: &Look, title: &str, inside: impl FnOnce(&mut Ui) -> R) -> R {
    ui::Frame::NONE
        .fill(look.color(look.palette.surface_sunken))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(ui::Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                ui::RichText::new(title)
                    .font(look.strong(12.0))
                    .color(look.quiet()),
            );
            ui.add_space(4.0);
            inside(ui)
        })
        .inner
}

fn centred(ui: &mut Ui, text: ui::RichText) {
    ui.vertical_centered(|ui| ui.label(text));
}

impl Page<'_> {
    /// Draws the page. `false` if the forecast is all in the past, and there is nothing to draw.
    /// `open` is the day whose hours are shown.
    pub fn show(&self, ui: &mut Ui, look: &Look, open: &mut Option<u32>) -> bool {
        let Some(now) = self.forecast.now(self.now) else {
            return false;
        };
        // Room is left for the scroll bar.
        let width = (ui.available_width() - 12.0).min(WIDEST);
        let left = ui.cursor().left() + (ui.available_width() - width) / 2.0;
        let area = Rect::from_min_max(
            pos2(left, ui.cursor().top()),
            pos2(left + width, f32::INFINITY),
        );
        let days = self.forecast.days(self.zone, self.now);
        let used = ui
            .scope_builder(UiBuilder::new().max_rect(area), |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
                if self.stale {
                    let ink = look.color(look.palette.status_warning_fg);
                    let text = tr("No connection: this is the forecast from before.");
                    centred(ui, ui::RichText::new(text).color(ink));
                }
                self.now_block(ui, look, now, days.first());
                if let Some(headline) = self.headline() {
                    let ink = look.color(look.palette.accent_default);
                    centred(
                        ui,
                        ui::RichText::new(headline)
                            .font(look.medium(15.0))
                            .color(ink),
                    );
                }
                card(ui, look, tr("Next hours"), |ui| {
                    let hours = self.forecast.hours(self.now, 24);
                    self.hours(ui, look, "next hours", &hours, true);
                });
                card(ui, look, tr("Coming days"), |ui| {
                    self.days(ui, look, &days, open);
                });
                self.details(ui, look, days.first());
                ui.add_space(2.0);
                let credit = format!(
                    "{}  ·  {}",
                    tiempo_core::CREDIT,
                    nodalix_online::places::CREDIT
                );
                centred(
                    ui,
                    ui::RichText::new(credit)
                        .font(look.regular(11.0))
                        .color(look.faint()),
                );
            })
            .response
            .rect;
        ui.expand_to_include_rect(used);
        true
    }

    fn now_block(&self, ui: &mut Ui, look: &Look, now: &tiempo_core::Moment, today: Option<&Day>) {
        let sky_now = sky(now.symbol());
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 128.0), Sense::hover());
        let range = today.map(|today| {
            format!(
                "{} {}   {} {}",
                tr("High"),
                self.units.degrees(today.high),
                tr("Low"),
                self.units.degrees(today.low)
            )
        });
        let temperature = self.units.degrees(now.temperature);
        let spoken = format!("{}, {temperature}", sky_name(sky_now.sky));
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, &spoken));
        let painter = ui.painter();
        let big = painter.layout_no_wrap(temperature, look.regular(66.0), look.ink());
        let name =
            painter.layout_no_wrap(sky_name(sky_now.sky).into(), look.medium(17.0), look.ink());
        let range = range.map(|r| painter.layout_no_wrap(r, look.regular(13.0), look.quiet()));
        let words = big
            .size()
            .x
            .max(name.size().x)
            .max(range.as_ref().map_or(0.0, |r| r.size().x));
        let start = rect.center().x - (108.0 + 22.0 + words) / 2.0;
        picture::paint(
            painter,
            look,
            Rect::from_min_size(pos2(start, rect.center().y - 54.0), vec2(108.0, 108.0)),
            sky_now,
        );
        let x = start + 130.0;
        let name_top = rect.top() + big.size().y - 4.0;
        painter.galley(pos2(x, rect.top() - 2.0), big, look.ink());
        let range_top = name_top + name.size().y + 2.0;
        painter.galley(pos2(x, name_top), name, look.ink());
        if let Some(range) = range {
            painter.galley(pos2(x, range_top), range, look.quiet());
        }
    }

    /// "Rain from 17:00", when rain or snow is coming, going or staying.
    pub fn headline(&self) -> Option<String> {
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

    /// A strip of hours that scrolls sideways.
    fn hours(&self, ui: &mut Ui, look: &Look, salt: &str, hours: &[Hour], first_is_now: bool) {
        ui::ScrollArea::horizontal()
            .id_salt(salt)
            .max_height(HOURS_HEIGHT)
            .show(ui, |ui| {
                let size = vec2(HOUR_WIDTH * hours.len() as f32, HOURS_HEIGHT);
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                for (index, hour) in hours.iter().enumerate() {
                    let column = Rect::from_min_size(
                        rect.min + vec2(HOUR_WIDTH * index as f32, 0.0),
                        vec2(HOUR_WIDTH, HOURS_HEIGHT),
                    );
                    if !ui.is_rect_visible(column) {
                        continue;
                    }
                    let when = if index == 0 && first_is_now {
                        tr("Now").to_string()
                    } else {
                        clock(hour.time, self.zone)
                    };
                    let painter = ui.painter();
                    let x = column.center().x;
                    let write = |y: f32, text: &str, font: ui::FontId, ink: Color32| {
                        painter.text(pos2(x, y), Align2::CENTER_TOP, text, font, ink);
                    };
                    write(column.top(), &when, look.regular(12.0), look.quiet());
                    write(
                        column.top() + 54.0,
                        &self.units.degrees(hour.temperature),
                        look.medium(14.0),
                        look.ink(),
                    );
                    if let Some(chance) = chance(hour.chance) {
                        write(
                            column.top() + 76.0,
                            &chance,
                            look.regular(11.0),
                            look.color(look.palette.accent_default),
                        );
                    }
                    let place =
                        Rect::from_center_size(pos2(x, column.top() + 35.0), vec2(30.0, 30.0));
                    picture::paint(painter, look, place, sky(&hour.symbol));
                }
            });
    }

    fn days(&self, ui: &mut Ui, look: &Look, days: &[Day], open: &mut Option<u32>) {
        let coldest = days.iter().map(|d| d.low).fold(f64::MAX, f64::min);
        let warmest = days.iter().map(|d| d.high).fold(f64::MIN, f64::max);
        let span = (warmest - coldest).max(1.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        for (index, day) in days.iter().enumerate() {
            let hours = self.forecast.hours_of(self.zone, day, self.now);
            let sense = if hours.is_empty() {
                Sense::hover()
            } else {
                Sense::click()
            };
            let (rect, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), DAY_HEIGHT), sense);
            let name = if index == 0 {
                tr("Today").to_string()
            } else {
                let weekday = u8::try_from(day.weekday).unwrap_or_default();
                format!("{} {}", dates::weekday_short(weekday), day.day)
            };
            // Days are read by their daytime sky, whatever MET calls it.
            let mut day_sky = sky(&day.symbol);
            day_sky.night = false;
            let (low, high) = (self.units.degrees(day.low), self.units.degrees(day.high));
            let spoken = format!("{name}, {}, {low} – {high}", sky_name(day_sky.sky));
            let shown = *open == Some(day.day);
            let enabled = !hours.is_empty();
            response.widget_info(|| WidgetInfo::selected(Role::Button, enabled, shown, &spoken));
            let hover = ui.ctx().animate_bool_responsive(
                response.id,
                enabled && (response.hovered() || response.has_focus()),
            );
            let painter = ui.painter();
            painter.rect_filled(rect, 8.0, theme::row_fill(look, hover, false));
            if index > 0 {
                painter.hline(
                    rect.x_range(),
                    rect.top(),
                    Stroke::new(1.0, look.color(look.palette.border_subtle)),
                );
            }
            let y = rect.center().y;
            let write = |x: f32, align: Align2, text: &str, ink: Color32| {
                painter.text(
                    pos2(rect.left() + x, y),
                    align,
                    text,
                    look.medium(13.5),
                    ink,
                );
            };
            write(4.0, Align2::LEFT_CENTER, &name, look.ink());
            picture::paint(
                painter,
                look,
                Rect::from_center_size(pos2(rect.left() + 104.0, y), vec2(28.0, 28.0)),
                day_sky,
            );
            if let Some(chance) = chance(day.chance) {
                painter.text(
                    pos2(rect.left() + 126.0, y),
                    Align2::LEFT_CENTER,
                    chance,
                    look.regular(11.0),
                    look.color(look.palette.accent_default),
                );
            }
            write(212.0, Align2::RIGHT_CENTER, &low, look.quiet());
            let right = rect.width() - 4.0;
            write(right, Align2::RIGHT_CENTER, &high, look.ink());
            // Its temperatures as a stretch of the whole week's.
            let bar = Rect::from_min_max(
                pos2(rect.left() + 224.0, y - 3.0),
                pos2(rect.left() + right - 46.0, y + 3.0),
            );
            painter.rect_filled(bar, 3.0, look.ink().gamma_multiply(0.08));
            let along = |t: f64| bar.left() + ((t - coldest) / span) as f32 * bar.width();
            let mut stretch = Rect::from_min_max(
                pos2(along(day.low), bar.top()),
                pos2(along(day.high), bar.bottom()),
            );
            stretch.max.x = stretch.max.x.max(stretch.min.x + 6.0);
            painter.rect_filled(stretch, 3.0, look.color(look.palette.accent_default));

            if response.clicked() {
                *open = (!shown).then_some(day.day);
            }
            // A day opens to show its own hours.
            let id = Id::unique(("day hours", day.year, day.month, day.day));
            let openness = ui.ctx().animate_bool_responsive(id, *open == Some(day.day));
            if openness > 0.0 && !hours.is_empty() {
                let size = vec2(ui.available_width(), (HOURS_HEIGHT + 14.0) * openness);
                let (strip, _) = ui.allocate_exact_size(size, Sense::hover());
                let mut child = ui.new_child(
                    UiBuilder::new()
                        .id_salt(id)
                        .max_rect(strip.translate(vec2(0.0, 8.0))),
                );
                child.shrink_clip_rect(strip);
                child.set_opacity(openness);
                self.hours(&mut child, look, "day", &hours, index == 0);
            }
        }
    }

    fn details(&self, ui: &mut Ui, look: &Look, today: Option<&Day>) {
        let Some(now) = self.forecast.now(self.now) else {
            return;
        };
        let mut cards: Vec<(&str, String, String)> = vec![(
            tr("Feels like"),
            self.units.degrees(now.feels_like()),
            String::new(),
        )];
        if let Some(wind) = now.wind {
            let mut note = now
                .wind_from
                .map_or_else(String::new, |d| tr(WINDS[compass(d)]).to_string());
            if let Some(gust) = now.gust {
                let gusts = format!("{} {}", tr("Gusts"), self.units.speed(gust));
                note = if note.is_empty() {
                    gusts
                } else {
                    format!("{note} · {gusts}")
                };
            }
            cards.push((tr("Wind"), self.units.speed(wind), note));
        }
        if let Some(today) = today {
            let depth = self.units.depth(today.rain);
            let depth = nodalix_base::decimals(depth, nodalix_base::spanish());
            // Spanish writes decimals with a comma.
            let depth = if nodalix_base::spanish() {
                depth.replace('.', ",")
            } else {
                depth
            };
            cards.push((tr("Rain today"), depth, String::new()));
        }
        if let Some(humidity) = now.humidity {
            let note = now.dew_point.map_or_else(String::new, |d| {
                format!("{} {}", tr("Dew point"), self.units.degrees(d))
            });
            cards.push((tr("Humidity"), format!("{humidity:.0} %"), note));
        }
        if let Some(pressure) = now.pressure {
            cards.push((tr("Pressure"), format!("{pressure:.0} hPa"), String::new()));
        }
        if let Some(uv) = now.uv {
            cards.push((
                tr("UV index"),
                format!("{uv:.0}"),
                tr("With clear sky").into(),
            ));
        }
        let at = |time: Option<i64>| time.map_or_else(|| "—".into(), |t| clock(t, self.zone));
        if let Some(sun) = self.sun {
            cards.push((tr("Sunrise"), at(sun.rise), String::new()));
            cards.push((tr("Sunset"), at(sun.set), String::new()));
        }

        let width = ui.available_width();
        let columns: usize = if width >= 640.0 {
            4
        } else if width >= 460.0 {
            3
        } else {
            2
        };
        let gap = 10.0;
        let size = vec2((width - gap * (columns - 1) as f32) / columns as f32, 86.0);
        let rows = cards.len().div_ceil(columns);
        let (area, _) = ui.allocate_exact_size(
            vec2(width, rows as f32 * (size.y + gap) - gap),
            Sense::hover(),
        );
        for (index, (title, value, note)) in cards.iter().enumerate() {
            let at = vec2(
                (index % columns) as f32 * (size.x + gap),
                (index / columns) as f32 * (size.y + gap),
            );
            let rect = Rect::from_min_size(area.min + at, size);
            let spoken = format!("{title}: {value} {note}");
            ui.interact(rect, Id::unique(("detail", title)), Sense::hover())
                .widget_info(|| WidgetInfo::labeled(Role::Label, true, spoken.trim()));
            let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
            painter.rect_filled(
                rect,
                CornerRadius::same(14),
                look.color(look.palette.surface_sunken),
            );
            let x = rect.left() + 14.0;
            painter.text(
                pos2(x, rect.top() + 11.0),
                Align2::LEFT_TOP,
                title,
                look.strong(12.0),
                look.quiet(),
            );
            painter.text(
                pos2(x, rect.top() + 32.0),
                Align2::LEFT_TOP,
                value,
                look.medium(21.0),
                look.ink(),
            );
            painter.text(
                pos2(x, rect.bottom() - 9.0),
                Align2::LEFT_BOTTOM,
                note,
                look.regular(11.5),
                look.quiet(),
            );
            if *title == tr("Wind") {
                if let Some(from) = now.wind_from {
                    let centre = pos2(rect.right() - 24.0, rect.top() + 26.0);
                    picture::wind_arrow(&painter, centre, 9.0, from as f32, look.quiet());
                }
            }
        }
    }
}
