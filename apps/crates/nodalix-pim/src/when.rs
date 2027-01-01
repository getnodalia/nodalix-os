//! A date or a date and time as iCalendar writes it, and what it means here.

use std::cell::RefCell;
use std::collections::HashMap;

use glib::TimeZone;

use crate::date::Date;
use crate::ical::Property;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Zone {
    Utc,
    /// Whatever the clock here says: all-day dates and times written without a zone.
    Floating,
    Named(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct When {
    pub date: Date,
    /// Hour, minute and second; `None` for a whole day.
    pub time: Option<(u8, u8, u8)>,
    pub zone: Zone,
}

/// The system's time zone database entry for an iCalendar TZID. Some programs prefix the name
/// with a path of their own (`/freeassociation.sourceforge.net/Europe/Madrid`).
pub fn zone_by_id(id: &str) -> Option<TimeZone> {
    // GLib reads the zone's file again every time nothing else holds it, and a calendar asks
    // for the same few zones thousands of times.
    thread_local! {
        static KNOWN: RefCell<HashMap<String, Option<TimeZone>>> = RefCell::default();
    }
    KNOWN.with(|known| {
        if let Some(zone) = known.borrow().get(id) {
            return zone.clone();
        }
        let zone = read_zone(id);
        known.borrow_mut().insert(id.to_owned(), zone.clone());
        zone
    })
}

fn read_zone(id: &str) -> Option<TimeZone> {
    let parts: Vec<&str> = id.split('/').filter(|p| !p.is_empty()).collect();
    (1..=parts.len().min(3)).rev().find_map(|n| {
        let tail = parts[parts.len() - n..].join("/");
        TimeZone::from_identifier(Some(&tail))
    })
}

impl When {
    pub fn day(date: Date) -> Self {
        Self {
            date,
            time: None,
            zone: Zone::Floating,
        }
    }

    pub fn at(date: Date, hour: u8, minute: u8, zone: Zone) -> Self {
        Self {
            date,
            time: Some((hour.min(23), minute.min(59), 0)),
            zone,
        }
    }

    /// Reads `20270105`, `20270105T140000` or `20270105T130000Z`.
    pub fn parse(value: &str, tzid: Option<&str>) -> Option<Self> {
        let value = value.trim();
        if !value.is_ascii() || value.len() < 8 {
            return None;
        }
        let number = |from: usize, to: usize| value.get(from..to)?.parse::<u32>().ok();
        let date = Date::new(
            number(0, 4)? as i32,
            number(4, 6)? as u8,
            number(6, 8)? as u8,
        )?;
        if value.len() == 8 {
            return Some(Self::day(date));
        }
        if value.as_bytes()[8] != b'T' {
            return None;
        }
        let (hour, minute, second) = (number(9, 11)?, number(11, 13)?, number(13, 15)?);
        if hour > 23 || minute > 59 || second > 60 {
            return None;
        }
        let zone = match (value.get(15..), tzid) {
            (Some("Z"), _) => Zone::Utc,
            (_, Some(id)) => Zone::Named(id.to_string()),
            _ => Zone::Floating,
        };
        Some(Self {
            date,
            time: Some((hour as u8, minute as u8, second.min(59) as u8)),
            zone,
        })
    }

    pub fn from_property(property: &Property) -> Option<Self> {
        Self::parse(&property.value, property.param("TZID"))
    }

    /// The parameters and value to write this back with.
    pub fn property(&self) -> (String, String) {
        let date = format!(
            "{:04}{:02}{:02}",
            self.date.year, self.date.month, self.date.day
        );
        let Some((hour, minute, second)) = self.time else {
            return ("VALUE=DATE".to_string(), date);
        };
        let value = format!("{date}T{hour:02}{minute:02}{second:02}");
        match &self.zone {
            Zone::Utc => (String::new(), format!("{value}Z")),
            Zone::Floating => (String::new(), value),
            Zone::Named(id) => (format!("TZID={id}"), value),
        }
    }

    /// The zone this is written in; `local` where it has none of its own or names one that is
    /// not known here.
    pub fn time_zone(&self, local: &TimeZone) -> TimeZone {
        match &self.zone {
            Zone::Utc => TimeZone::utc(),
            Zone::Floating => local.clone(),
            Zone::Named(id) => zone_by_id(id).unwrap_or_else(|| local.clone()),
        }
    }

    /// Seconds since the epoch. A whole day is its local midnight.
    pub fn instant(&self, local: &TimeZone) -> i64 {
        let (hour, minute, second) = self.time.unwrap_or_default();
        instant(&self.time_zone(local), self.date, hour, minute, second)
    }

    /// The same moment as the clock in `local` shows it. A whole day stays itself.
    pub fn in_zone(&self, local: &TimeZone) -> (Date, Option<(u8, u8, u8)>) {
        if self.time.is_none() {
            return (self.date, None);
        }
        let (date, time) = wall(local, self.instant(local));
        (date, Some(time))
    }
}

/// The moment a wall clock in `zone` shows this. A time that the clock skips (the spring change)
/// is moved forward, to when the clock has it again.
pub fn instant(zone: &TimeZone, date: Date, hour: u8, minute: u8, second: u8) -> i64 {
    let at = |hour: u8| {
        glib::DateTime::new(
            zone,
            date.year,
            i32::from(date.month),
            i32::from(date.day),
            i32::from(hour),
            i32::from(minute),
            f64::from(second),
        )
        .ok()
    };
    at(hour)
        .or_else(|| at((hour + 1).min(23)))
        .map_or_else(|| date.number() * 86_400, |d| d.to_unix())
}

/// What the clock in `zone` shows at `instant`.
pub fn wall(zone: &TimeZone, instant: i64) -> (Date, (u8, u8, u8)) {
    let shown = glib::DateTime::from_unix_utc(instant)
        .and_then(|utc| utc.to_timezone(zone))
        .ok();
    match shown {
        Some(d) => (
            Date {
                year: d.year(),
                month: d.month() as u8,
                day: d.day_of_month() as u8,
            },
            (d.hour() as u8, d.minute() as u8, d.seconds() as u8),
        ),
        None => (Date::from_number(instant.div_euclid(86_400)), (0, 0, 0)),
    }
}

/// Today, here.
pub fn today(local: &TimeZone) -> Date {
    wall(local, glib::real_time() / 1_000_000).0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn madrid() -> TimeZone {
        zone_by_id("Europe/Madrid").expect("tzdata")
    }

    #[test]
    fn a_zone_asked_for_again_is_not_read_again() {
        let started = std::time::Instant::now();
        for _ in 0..20_000 {
            assert!(zone_by_id("Europe/Madrid").is_some());
        }
        // Reading the zone's file each time takes seconds; a zone that is kept, milliseconds.
        assert!(started.elapsed().as_secs_f64() < 1.0);
    }

    #[test]
    fn the_three_written_forms() {
        let day = When::parse("20270105", None).unwrap();
        assert_eq!(day.time, None);
        assert_eq!(day.property(), ("VALUE=DATE".into(), "20270105".into()));
        let utc = When::parse("20270105T130000Z", None).unwrap();
        assert_eq!(utc.zone, Zone::Utc);
        assert_eq!(utc.property().1, "20270105T130000Z");
        let named = When::parse("20270105T140000", Some("Europe/Madrid")).unwrap();
        assert_eq!(named.property().0, "TZID=Europe/Madrid");
        assert_eq!(named.instant(&TimeZone::utc()), utc.instant(&madrid()));
        assert_eq!(utc.in_zone(&madrid()).1, Some((14, 0, 0)));
    }

    #[test]
    fn prefixed_zone_names_are_known() {
        assert!(zone_by_id("/freeassociation.sourceforge.net/Europe/Madrid").is_some());
        assert!(zone_by_id("/x/y/America/Argentina/Buenos_Aires").is_some());
        assert!(zone_by_id("Romance Standard Time").is_none());
    }

    #[test]
    fn nonsense_is_not_a_date() {
        for bad in [
            "",
            "2027",
            "20270230",
            "20270105X1",
            "20270105T2500",
            "２０２７０１０５",
        ] {
            assert!(When::parse(bad, None).is_none(), "{bad}");
        }
    }

    #[test]
    fn the_skipped_hour_moves_forward() {
        // Madrid jumps from 02:00 to 03:00 on 2027-03-28.
        let skipped = When::parse("20270328T023000", Some("Europe/Madrid")).unwrap();
        // How far depends on the GLib version; never back, and never to midnight.
        let (hour, _, _) = skipped.in_zone(&madrid()).1.expect("a time");
        assert_eq!(hour, 3);
    }
}
