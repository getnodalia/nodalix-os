//! Calendar days: the arithmetic a month view and a recurrence need, without time zones.

/// A day of the proleptic Gregorian calendar. Ordered by time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Date {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

pub fn is_leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

pub fn month_length(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if is_leap(year) => 29,
        _ => 28,
    }
}

impl Date {
    /// `None` for a day that does not exist, such as 30 February.
    pub fn new(year: i32, month: u8, day: u8) -> Option<Self> {
        let valid = (1..=9999).contains(&year)
            && (1..=12).contains(&month)
            && day >= 1
            && day <= month_length(year, month);
        valid.then_some(Self { year, month, day })
    }

    /// Days since 1970-01-01.
    pub fn number(self) -> i64 {
        let year = i64::from(self.year) - i64::from(self.month <= 2);
        let era = year.div_euclid(400);
        let yoe = year - era * 400;
        let month = i64::from(self.month);
        let shifted = if month > 2 { month - 3 } else { month + 9 };
        let doy = (153 * shifted + 2) / 5 + i64::from(self.day) - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    /// The day that is `number` days after 1970-01-01.
    pub fn from_number(number: i64) -> Self {
        let z = number + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
        let year = (yoe + era * 400) as i32 + i32::from(month <= 2);
        Self { year, month, day }
    }

    pub fn plus_days(self, days: i64) -> Self {
        Self::from_number(self.number() + days)
    }

    /// The same day `months` later, or the last day of that month if it is shorter.
    pub fn plus_months(self, months: i32) -> Self {
        let total = self.year * 12 + i32::from(self.month) - 1 + months;
        let year = total.div_euclid(12);
        let month = total.rem_euclid(12) as u8 + 1;
        Self {
            year,
            month,
            day: self.day.min(month_length(year, month)),
        }
    }

    /// 0 is Monday, 6 is Sunday.
    pub fn weekday(self) -> u8 {
        (self.number() + 3).rem_euclid(7) as u8
    }

    /// The first day of this day's week, for weeks that start on `first` (0 is Monday).
    pub fn week_start(self, first: u8) -> Self {
        let back = (self.weekday() + 7 - first % 7) % 7;
        self.plus_days(-i64::from(back))
    }

    /// The ISO 8601 week number.
    pub fn iso_week(self) -> u8 {
        let thursday = self.plus_days(3 - i64::from(self.weekday()));
        let first = Self {
            year: thursday.year,
            month: 1,
            day: 1,
        };
        ((thursday.number() - first.number()) / 7 + 1) as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(year: i32, month: u8, day: u8) -> Date {
        Date::new(year, month, day).unwrap()
    }

    #[test]
    fn numbers_round_trip_across_years_and_leap_days() {
        assert_eq!(d(1970, 1, 1).number(), 0);
        for number in (-200_000..200_000).step_by(37) {
            assert_eq!(Date::from_number(number).number(), number);
        }
        assert_eq!(d(2028, 2, 28).plus_days(1), d(2028, 2, 29));
        assert_eq!(d(2027, 2, 28).plus_days(1), d(2027, 3, 1));
        assert!(Date::new(2027, 2, 29).is_none());
        assert!(Date::new(2027, 13, 1).is_none());
    }

    #[test]
    fn months_are_clamped_to_their_length() {
        assert_eq!(d(2027, 1, 31).plus_months(1), d(2027, 2, 28));
        assert_eq!(d(2027, 1, 15).plus_months(-1), d(2026, 12, 15));
        assert_eq!(d(2027, 11, 30).plus_months(14), d(2029, 1, 30));
    }

    #[test]
    fn weekdays_and_weeks() {
        // 2026-12-21 is a Monday.
        assert_eq!(d(2026, 12, 21).weekday(), 0);
        assert_eq!(d(2026, 12, 27).week_start(0), d(2026, 12, 21));
        assert_eq!(d(2026, 12, 27).week_start(6), d(2026, 12, 27));
        assert_eq!(d(2026, 12, 31).iso_week(), 53);
        assert_eq!(d(2027, 1, 1).iso_week(), 53);
        assert_eq!(d(2027, 1, 4).iso_week(), 1);
    }
}
