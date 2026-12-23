//! A line typed by a person as a title, a day, a time and how often: what Reminders adds and
//! what Calendar's quick event is made of.

use crate::date::Date;
use crate::event::Repeat;
use crate::task::Draft;

const WEEKDAYS: [&[&str]; 7] = [
    &["monday", "lunes"],
    &["tuesday", "martes"],
    &["wednesday", "miércoles", "miercoles"],
    &["thursday", "jueves"],
    &["friday", "viernes"],
    &["saturday", "sábado", "sabado"],
    &["sunday", "domingo"],
];

/// "cada semana", "every friday": how often, and from which day when it names one.
fn how_often(every: &str, word: &str, today: Date) -> Option<(Repeat, Option<Date>)> {
    if every != "cada" && every != "every" {
        return None;
    }
    let repeat = match word {
        "day" | "día" | "dia" => Repeat::Daily,
        "week" | "semana" => Repeat::Weekly,
        "month" | "mes" => Repeat::Monthly,
        "year" | "año" => Repeat::Yearly,
        _ => {
            let weekday = WEEKDAYS.iter().any(|names| names.contains(&word));
            let day = day_word(word, today).filter(|_| weekday)?;
            return Some((Repeat::Weekly, Some(day)));
        }
    };
    Some((repeat, None))
}

fn day_word(word: &str, today: Date) -> Option<Date> {
    match word {
        "today" | "hoy" => Some(today),
        "tomorrow" | "mañana" => Some(today.plus_days(1)),
        _ => {
            let wanted = WEEKDAYS.iter().position(|names| names.contains(&word))?;
            // The next such day; today's name means a week from now.
            let ahead = (wanted as i64 - i64::from(today.weekday()) + 6) % 7 + 1;
            Some(today.plus_days(ahead))
        }
    }
}

fn time_word(word: &str) -> Option<u16> {
    let (hour, minute) = word.split_once(':')?;
    if minute.len() != 2 {
        return None;
    }
    let (hour, minute): (u16, u16) = (hour.parse().ok()?, minute.parse().ok()?);
    (hour < 24 && minute < 60).then_some(hour * 60 + minute)
}

/// Reads a day, a time and how often from the end of what was typed, in Spanish or English: "Pan
/// mañana", "Call Ana friday at 18:00", "Factura hoy 9:30 !" (`!` flags it), "Regar cada día".
/// Only the end is read, so that a title that mentions a day in the middle keeps it.
pub fn quick(text: &str, today: Date) -> Draft {
    let mut words: Vec<&str> = text.split_whitespace().collect();
    let mut draft = Draft::default();
    loop {
        // Something must remain as the title.
        if words.len() < 2 {
            break;
        }
        let last = words[words.len() - 1];
        let lower = last.to_lowercase();
        let every = words[words.len() - 2].to_lowercase();
        let often = how_often(&every, &lower, today)
            .filter(|_| draft.repeat == Repeat::Never && words.len() > 2);
        if last == "!" && !draft.flagged {
            draft.flagged = true;
            words.pop();
        } else if let (None, Some(minute)) = (draft.due_minute, time_word(&lower)) {
            draft.due_minute = Some(minute);
            words.pop();
            let n = words.len();
            if n > 2 && words[n - 2..].join(" ").to_lowercase() == "a las" {
                words.truncate(n - 2);
            } else if n > 1 && words[n - 1].eq_ignore_ascii_case("at") {
                words.pop();
            }
        } else if let Some((repeat, day)) = often {
            draft.repeat = repeat;
            draft.due = draft.due.or(day);
            words.truncate(words.len() - 2);
        } else if let (None, Some(day)) = (draft.due, day_word(&lower, today)) {
            draft.due = Some(day);
            words.pop();
            if words.len() > 1 {
                let before = words[words.len() - 1].to_lowercase();
                if before == "el" || before == "on" {
                    words.pop();
                }
            }
        } else {
            break;
        }
    }
    let dated = draft.due_minute.is_some() || draft.repeat != Repeat::Never;
    if dated && draft.due.is_none() {
        draft.due = Some(today);
    }
    draft.title = words.join(" ");
    draft
}

#[cfg(test)]
mod tests {
    use super::*;

    fn today() -> Date {
        // A Monday.
        Date::new(2027, 1, 4).unwrap()
    }

    fn parsed(text: &str) -> (String, Option<u8>, Option<u16>, bool) {
        let d = quick(text, today());
        (d.title, d.due.map(|d| d.day), d.due_minute, d.flagged)
    }

    #[test]
    fn days_and_times_are_read_from_the_end() {
        let cases = [
            ("Pan", "Pan", None, None, false),
            ("Pan mañana", "Pan", Some(5), None, false),
            (
                "Llamar a Ana el viernes a las 18:00",
                "Llamar a Ana",
                Some(8),
                Some(1080),
                false,
            ),
            (
                "Call Ana friday at 18:00",
                "Call Ana",
                Some(8),
                Some(1080),
                false,
            ),
            ("Factura 9:30 !", "Factura", Some(4), Some(570), true),
            ("Gym monday", "Gym", Some(11), None, false),
            (
                "Buy the Friday paper",
                "Buy the Friday paper",
                None,
                None,
                false,
            ),
            ("mañana", "mañana", None, None, false),
            ("Ver 90:99", "Ver 90:99", None, None, false),
        ];
        for (text, title, day, minute, flagged) in cases {
            assert_eq!(
                parsed(text),
                (title.to_string(), day, minute, flagged),
                "{text}"
            );
        }
    }

    #[test]
    fn how_often_is_read_from_the_end_too() {
        let cases = [
            ("Regar cada día", "Regar", 4, Repeat::Daily),
            (
                "Water the plants every week",
                "Water the plants",
                4,
                Repeat::Weekly,
            ),
            (
                "Sacar la basura cada lunes",
                "Sacar la basura",
                11,
                Repeat::Weekly,
            ),
            ("Gym every friday at 18:00", "Gym", 8, Repeat::Weekly),
            ("Alquiler cada mes !", "Alquiler", 4, Repeat::Monthly),
            ("ITV mañana cada año", "ITV", 5, Repeat::Yearly),
        ];
        for (text, title, day, repeat) in cases {
            let draft = quick(text, today());
            assert_eq!(
                (draft.title.as_str(), draft.due.map(|d| d.day), draft.repeat),
                (title, Some(day), repeat),
                "{text}"
            );
        }
        // Only the end, and never the whole title.
        for text in ["Read every book", "cada día"] {
            let draft = quick(text, today());
            assert_eq!((draft.title.as_str(), draft.repeat), (text, Repeat::Never));
        }
    }
}
