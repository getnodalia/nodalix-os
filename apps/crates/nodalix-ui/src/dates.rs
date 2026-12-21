//! Dates in words, in the language the app speaks (which is not always the locale's).

use crate::spanish;

const MONTHS: [[&str; 12]; 2] = [
    [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ],
    [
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
    ],
];

const WEEKDAYS: [[&str; 7]; 2] = [
    [
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ],
    [
        "lunes",
        "martes",
        "miércoles",
        "jueves",
        "viernes",
        "sábado",
        "domingo",
    ],
];

fn language(es: bool) -> usize {
    usize::from(es)
}

fn capital(word: &str) -> String {
    let mut chars = word.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// `month` from 1. Capitalised, for a title.
pub fn month_name(month: u8) -> String {
    capital(MONTHS[language(spanish())][usize::from(month.clamp(1, 12) - 1)])
}

/// `weekday` from 0, Monday. Capitalised.
pub fn weekday_name(weekday: u8) -> String {
    capital(WEEKDAYS[language(spanish())][usize::from(weekday % 7)])
}

/// Three letters: `Mon`, `Lun`.
pub fn weekday_short(weekday: u8) -> String {
    weekday_name(weekday).chars().take(3).collect()
}

/// "4 Jan 2027" / "4 ene 2027".
pub fn short_date((year, month, day): (i32, i32, i32)) -> String {
    let name = MONTHS[language(spanish())][usize::from((month.clamp(1, 12) - 1) as u8)];
    let short: String = name.chars().take(3).collect();
    format!("{day} {short} {year}")
}

fn long_in(es: bool, month: u8, day: u8, weekday: u8) -> String {
    let weekday = WEEKDAYS[language(es)][usize::from(weekday % 7)];
    let month = MONTHS[language(es)][usize::from(month.clamp(1, 12) - 1)];
    if es {
        format!("{}, {day} de {month}", capital(weekday))
    } else {
        format!("{weekday}, {month} {day}")
    }
}

/// "Monday, January 4" / "Lunes, 4 de enero".
pub fn long_date(month: u8, day: u8, weekday: u8) -> String {
    long_in(spanish(), month, day, weekday)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_dates_follow_each_language() {
        assert_eq!(long_in(false, 1, 4, 0), "Monday, January 4");
        assert_eq!(long_in(true, 1, 4, 0), "Lunes, 4 de enero");
        assert_eq!(long_in(true, 9, 12, 5), "Sábado, 12 de septiembre");
    }
}
