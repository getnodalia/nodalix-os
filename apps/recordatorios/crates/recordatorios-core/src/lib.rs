//! The lists Reminders shows and the quick way to add to them.

use glib::TimeZone;
use nodalix_pim::date::Date;
use nodalix_pim::task::{Draft, Task};

/// What the window is showing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum View {
    /// Due today or before.
    Today,
    /// With a date.
    Scheduled,
    All,
    Flagged,
    Completed,
    /// One list, by its identifier.
    List(String),
}

impl View {
    /// Whether the task belongs here. A list can show its done tasks too.
    pub fn holds(&self, task: &Task, today: Date, local: &TimeZone, show_done: bool) -> bool {
        let done = task.done();
        match self {
            Self::Completed => done,
            Self::List(uid) => task.list == *uid && (show_done || !done),
            _ if done => false,
            Self::Today => task.due(local).is_some_and(|(d, _)| d <= today),
            Self::Scheduled => task.due(local).is_some(),
            Self::All => true,
            Self::Flagged => task.flagged(),
        }
    }

    /// The number on its card.
    pub fn count(&self, tasks: &[Task], today: Date, local: &TimeZone) -> usize {
        tasks
            .iter()
            .filter(|t| self.holds(t, today, local, false))
            .count()
    }

    /// What a task added while looking at this starts out with.
    pub fn draft(&self, mut draft: Draft, today: Date) -> Draft {
        match self {
            Self::Today | Self::Scheduled if draft.due.is_none() => draft.due = Some(today),
            Self::Flagged => draft.flagged = true,
            _ => {}
        }
        draft
    }
}

const WEEKDAYS: [&[&str]; 7] = [
    &["monday", "lunes"],
    &["tuesday", "martes"],
    &["wednesday", "miércoles", "miercoles"],
    &["thursday", "jueves"],
    &["friday", "viernes"],
    &["saturday", "sábado", "sabado"],
    &["sunday", "domingo"],
];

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

/// Reads a day and a time from the end of what was typed, in Spanish or English: "Pan mañana",
/// "Call Ana friday at 18:00", "Factura hoy 9:30 !" (`!` flags it). Only the end is read, so that
/// a title that mentions a day in the middle keeps it.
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
    if draft.due_minute.is_some() && draft.due.is_none() {
        draft.due = Some(today);
    }
    draft.title = words.join(" ");
    draft
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodalix_pim::task::read;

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
    fn the_smart_lists() {
        let tasks = read(
            "l",
            &[
                "BEGIN:VTODO\nUID:1\nDUE;VALUE=DATE:20270101\nEND:VTODO".into(),
                "BEGIN:VTODO\nUID:2\nDUE;VALUE=DATE:20270110\nPRIORITY:1\nEND:VTODO".into(),
                "BEGIN:VTODO\nUID:3\nSTATUS:COMPLETED\nEND:VTODO".into(),
                "BEGIN:VTODO\nUID:4\nEND:VTODO".into(),
            ],
        );
        let utc = TimeZone::utc();
        let count = |view: View| view.count(&tasks, today(), &utc);
        assert_eq!(count(View::Today), 1);
        assert_eq!(count(View::Scheduled), 2);
        assert_eq!(count(View::All), 3);
        assert_eq!(count(View::Flagged), 1);
        assert_eq!(count(View::Completed), 1);
        assert_eq!(count(View::List("l".into())), 3);
        assert_eq!(count(View::List("other".into())), 0);
        assert!(View::List("l".into()).holds(&tasks[2], today(), &utc, true));
    }

    #[test]
    fn a_view_gives_new_tasks_its_traits() {
        assert_eq!(
            View::Today.draft(Draft::default(), today()).due,
            Some(today())
        );
        assert!(View::Flagged.draft(Draft::default(), today()).flagged);
        assert_eq!(View::All.draft(Draft::default(), today()), Draft::default());
    }
}
