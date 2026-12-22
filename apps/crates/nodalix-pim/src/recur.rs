//! Which days and times a repeating item happens on.
//!
//! The rule is expanded on the wall clock of the item's own zone ("every Monday at 9" stays at 9
//! through the clock changes); the `rrule` crate does the calendar work, with the wall time
//! handed to it as if it were UTC.

use chrono::{Datelike, TimeZone as _, Timelike};
use glib::TimeZone;
use rrule::{RRule, RRuleSet, Tz, Unvalidated};

use crate::date::Date;
use crate::when::{wall, When};

/// Occurrences asked for at once, at most: a month view never needs more.
const LIMIT: u16 = 2000;

/// A wall clock date and time.
pub type Wall = (Date, (u8, u8, u8));

fn chrono_of((date, (hour, minute, second)): Wall) -> Option<chrono::DateTime<Tz>> {
    Tz::UTC
        .with_ymd_and_hms(
            date.year,
            u32::from(date.month),
            u32::from(date.day),
            u32::from(hour),
            u32::from(minute),
            u32::from(second),
        )
        .single()
}

/// `UNTIL` must be said in the same terms as the start: a moment in UTC is turned into the wall
/// time of the item's zone, and a day means the whole of it.
fn rule_for_wall_time(rule: &str, zone: &TimeZone) -> String {
    rule.split(';')
        .map(|part| {
            let Some(until) = part.strip_prefix("UNTIL=") else {
                return part.to_string();
            };
            match When::parse(until, None) {
                Some(w) if w.time.is_none() => format!("UNTIL={}T235959Z", w.property().1),
                Some(w) => {
                    let (date, (h, m, s)) = match w.zone {
                        crate::when::Zone::Utc => wall(zone, w.instant(zone)),
                        _ => (w.date, w.time.unwrap_or_default()),
                    };
                    format!(
                        "UNTIL={:04}{:02}{:02}T{h:02}{m:02}{s:02}Z",
                        date.year, date.month, date.day
                    )
                }
                None => part.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join(";")
}

/// The starts of `rule` from `start` that fall between `from` and `to` (both included), oldest
/// first. A rule that cannot be read gives just the start.
pub fn expand(start: Wall, rule: &str, zone: &TimeZone, from: Date, to: Date) -> Vec<Wall> {
    let alone = || {
        if start.0 <= to && start.0 >= from {
            vec![start]
        } else {
            Vec::new()
        }
    };
    let Some(first) = chrono_of(start) else {
        return alone();
    };
    let parsed = rule_for_wall_time(rule, zone)
        .parse::<RRule<Unvalidated>>()
        .ok()
        .and_then(|r| r.validate(first).ok());
    let (Some(rule), Some(after), Some(before)) = (
        parsed,
        chrono_of((from, (0, 0, 0))),
        chrono_of((to, (23, 59, 59))),
    ) else {
        return alone();
    };
    RRuleSet::new(first)
        .rrule(rule)
        .after(after)
        .before(before)
        .all(LIMIT)
        .dates
        .into_iter()
        .filter_map(|d| {
            let date = Date::new(d.year(), d.month() as u8, d.day() as u8)?;
            Some((date, (d.hour() as u8, d.minute() as u8, d.second() as u8)))
        })
        .filter(|(date, _)| *date >= from && *date <= to)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(year: i32, month: u8, day: u8) -> Date {
        Date::new(year, month, day).unwrap()
    }

    fn days(rule: &str, start: Date, from: Date, to: Date) -> Vec<(u8, u8)> {
        expand((start, (9, 0, 0)), rule, &TimeZone::utc(), from, to)
            .into_iter()
            .map(|(date, _)| (date.month, date.day))
            .collect()
    }

    #[test]
    fn weekly_on_two_days() {
        assert_eq!(
            days(
                "FREQ=WEEKLY;BYDAY=MO,WE;COUNT=5",
                d(2027, 1, 4),
                d(2027, 1, 1),
                d(2027, 2, 1)
            ),
            [(1, 4), (1, 6), (1, 11), (1, 13), (1, 18)]
        );
    }

    #[test]
    fn the_last_friday_of_the_month() {
        assert_eq!(
            days(
                "FREQ=MONTHLY;BYDAY=-1FR",
                d(2027, 1, 29),
                d(2027, 2, 1),
                d(2027, 3, 31)
            ),
            [(2, 26), (3, 26)]
        );
    }

    #[test]
    fn until_as_a_day_or_a_moment_includes_the_last_one() {
        let want = [(1, 4), (1, 5), (1, 6)];
        for rule in [
            "FREQ=DAILY;UNTIL=20270106",
            "FREQ=DAILY;UNTIL=20270106T090000Z",
        ] {
            assert_eq!(
                days(rule, d(2027, 1, 4), d(2027, 1, 1), d(2027, 2, 1)),
                want,
                "{rule}"
            );
        }
    }

    #[test]
    fn an_old_daily_event_is_found_years_later() {
        assert_eq!(
            days("FREQ=DAILY", d(2015, 1, 1), d(2027, 3, 1), d(2027, 3, 2)),
            [(3, 1), (3, 2)]
        );
    }

    #[test]
    fn an_unreadable_rule_leaves_the_first_one() {
        assert_eq!(
            days(
                "FREQ=SOMETIMES",
                d(2027, 1, 4),
                d(2027, 1, 1),
                d(2027, 2, 1)
            ),
            [(1, 4)]
        );
    }
}
