// SPDX-License-Identifier: GPL-3.0-or-later
//! What the clock's menu counts: the days of a month and how long ago something came.

use chrono::{Datelike, Days, Months, NaiveDate, NaiveDateTime};

const MONTHS: [&str; 12] = [
    "enero",
    "febrero",
    "marzo",
    "abril",
    "mayo",
    "junio",
    "julio",
    "agosto",
    "septiembre",
    "octubre",
    "noviembre",
    "diciembre",
];
const WEEKDAYS: [&str; 7] = [
    "lunes",
    "martes",
    "miércoles",
    "jueves",
    "viernes",
    "sábado",
    "domingo",
];

/// "jueves, 24 de diciembre".
pub fn day_name(day: NaiveDate) -> String {
    format!(
        "{}, {} de {}",
        WEEKDAYS[day.weekday().num_days_from_monday() as usize],
        day.day(),
        MONTHS[day.month0() as usize]
    )
}

/// "Diciembre de 2026".
pub fn month_name(month: NaiveDate) -> String {
    let name = MONTHS[month.month0() as usize];
    let (first, rest) = name.split_at(1);
    format!("{}{rest} de {}", first.to_uppercase(), month.year())
}

/// The first day of the month before or after, `by` months away.
pub fn month_from(month: NaiveDate, by: i32) -> NaiveDate {
    let first = month.with_day(1).unwrap_or(month);
    let months = Months::new(by.unsigned_abs());
    let there = if by < 0 {
        first.checked_sub_months(months)
    } else {
        first.checked_add_months(months)
    };
    there.unwrap_or(first)
}

/// The six weeks shown for a month, each day in its place under Monday to Sunday.
pub fn weeks(month: NaiveDate) -> Vec<NaiveDate> {
    let first = month_from(month, 0);
    let before = Days::new(first.weekday().num_days_from_monday().into());
    let start = first.checked_sub_days(before).unwrap_or(first);
    start.iter_days().take(42).collect()
}

/// When something that came at `then` came, said at `now`.
pub fn ago(now: NaiveDateTime, then: NaiveDateTime) -> String {
    let minutes = (now - then).num_minutes();
    let days = (now.date() - then.date()).num_days();
    if minutes < 1 {
        "Ahora".into()
    } else if minutes < 60 {
        format!("Hace {minutes} min")
    } else if days < 1 {
        then.format("%H:%M").to_string()
    } else if days < 2 {
        "Ayer".into()
    } else {
        let month = &MONTHS[then.month0() as usize][..3];
        format!("{} {month}", then.day())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    #[test]
    fn a_day_and_a_month_are_said_in_spanish() {
        assert_eq!(day_name(day(2026, 12, 24)), "jueves, 24 de diciembre");
        assert_eq!(month_name(day(2027, 1, 1)), "Enero de 2027");
    }

    #[test]
    fn months_turn_over_the_year() {
        assert_eq!(month_from(day(2026, 12, 24), 1), day(2027, 1, 1));
        assert_eq!(month_from(day(2027, 1, 31), -1), day(2026, 12, 1));
        assert_eq!(month_from(day(2026, 12, 24), 0), day(2026, 12, 1));
    }

    #[test]
    fn a_month_is_six_weeks_from_a_monday() {
        let days = weeks(day(2026, 12, 24));
        assert_eq!(days.len(), 42);
        assert_eq!(days[0], day(2026, 11, 30));
        assert_eq!(days[1], day(2026, 12, 1));
        assert_eq!(days[41], day(2027, 1, 10));
        // A month that starts on a Monday starts in the corner.
        assert_eq!(weeks(day(2027, 2, 14))[0], day(2027, 2, 1));
    }

    #[test]
    fn how_long_ago_is_said_the_short_way() {
        let now = day(2026, 12, 24).and_hms_opt(14, 0, 0).unwrap();
        let at = |d: u32, hour, minute| day(2026, 12, d).and_hms_opt(hour, minute, 0).unwrap();
        assert_eq!(ago(now, at(24, 14, 0)), "Ahora");
        assert_eq!(ago(now, at(24, 13, 55)), "Hace 5 min");
        assert_eq!(ago(now, at(24, 9, 5)), "09:05");
        assert_eq!(ago(now, at(23, 23, 59)), "Ayer");
        assert_eq!(ago(now, at(2, 10, 0)), "2 dic");
        // A clock set back must not give a negative wait.
        assert_eq!(ago(now, at(24, 14, 30)), "Ahora");
    }
}
