// SPDX-License-Identifier: GPL-3.0-or-later
//! The date and time in the middle of the bar.

use chrono::{Datelike, NaiveDateTime, Timelike};

const DAYS_ES: [&str; 7] = ["lun", "mar", "mié", "jue", "vie", "sáb", "dom"];
const MONTHS_ES: [&str; 12] = [
    "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic",
];
const DAYS_EN: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const MONTHS_EN: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Whether the person's locale is Spanish, going by the variables in their order of precedence.
pub fn spanish(variable: impl Fn(&str) -> Option<String>) -> bool {
    ["LC_ALL", "LC_TIME", "LANG"]
        .into_iter()
        .find_map(|name| variable(name).filter(|value| !value.is_empty()))
        .is_some_and(|value| value.starts_with("es"))
}

pub fn label(now: NaiveDateTime, spanish: bool) -> String {
    let (days, months) = if spanish {
        (&DAYS_ES, &MONTHS_ES)
    } else {
        (&DAYS_EN, &MONTHS_EN)
    };
    let day = days[now.weekday().num_days_from_monday() as usize];
    let month = months[now.month0() as usize];
    format!(
        "{day} {} {month}  {:02}:{:02}",
        now.day(),
        now.hour(),
        now.minute()
    )
}

/// How long until the label changes.
pub fn until_next_minute(now: NaiveDateTime) -> std::time::Duration {
    let second = u64::from(now.second().min(59));
    std::time::Duration::from_secs(60 - second)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moment(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").expect("a date")
    }

    #[test]
    fn the_label_is_written_in_the_persons_language() {
        let now = moment("2026-12-24 07:05:09");
        assert_eq!(label(now, true), "jue 24 dic  07:05");
        assert_eq!(label(now, false), "Thu 24 Dec  07:05");
    }

    #[test]
    fn the_locale_variables_are_read_in_order() {
        let only = |name: &'static str, value: &'static str| {
            move |asked: &str| (asked == name).then(|| value.to_string())
        };
        assert!(spanish(only("LANG", "es_ES.UTF-8")));
        assert!(!spanish(only("LANG", "en_GB.UTF-8")));
        let both = |asked: &str| match asked {
            "LC_ALL" => Some("C".to_string()),
            "LANG" => Some("es_ES.UTF-8".to_string()),
            _ => None,
        };
        assert!(!spanish(both));
    }

    #[test]
    fn the_wait_ends_when_the_minute_does() {
        let now = moment("2026-12-24 07:05:59");
        assert_eq!(until_next_minute(now).as_secs(), 1);
    }
}
