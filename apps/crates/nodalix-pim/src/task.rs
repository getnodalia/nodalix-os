//! Tasks (`VTODO`): what a task list holds.

use glib::TimeZone;

use crate::date::Date;
use crate::event::{alarm_of, set_alarm, stamp, Repeat};
use crate::ical::{self, Component};
use crate::recur;
use crate::when::{instant, wall, When, Zone};

#[derive(Clone, Debug)]
pub struct Task {
    /// The list it is in.
    pub list: String,
    pub component: Component,
}

/// What the editor changes. The date and time are those of the clock here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Draft {
    pub title: String,
    pub notes: String,
    pub due: Option<Date>,
    /// Minutes after midnight, when it is due at a time and not just on a day.
    pub due_minute: Option<u16>,
    pub flagged: bool,
    /// Only a reminder with a day can repeat.
    pub repeat: Repeat,
}

pub fn read(list: &str, objects: &[String]) -> Vec<Task> {
    let mut out = Vec::new();
    for object in objects {
        let Some(tree) = ical::parse(object) else {
            continue;
        };
        let mut found = Vec::new();
        tree.into_all("VTODO", &mut found);
        out.extend(
            found
                .into_iter()
                .filter(|c| !c.text("UID").is_empty() && c.get("RECURRENCE-ID").is_none())
                .map(|component| Task {
                    list: list.to_string(),
                    component,
                }),
        );
    }
    out
}

impl Task {
    pub fn uid(&self) -> String {
        self.component.text("UID")
    }

    pub fn title(&self) -> String {
        self.component.text("SUMMARY")
    }

    pub fn done(&self) -> bool {
        self.component
            .text("STATUS")
            .eq_ignore_ascii_case("COMPLETED")
            || self.component.get("COMPLETED").is_some()
    }

    /// 1 to 4 is high priority in iCalendar; other programs call it a flag.
    pub fn flagged(&self) -> bool {
        matches!(
            self.component.text("PRIORITY").trim().parse::<u8>(),
            Ok(1..=4)
        )
    }

    /// The day it is due here, and the time if it has one.
    pub fn due(&self, local: &TimeZone) -> Option<(Date, Option<u16>)> {
        let when = self.component.get("DUE").and_then(When::from_property)?;
        let (date, time) = when.in_zone(local);
        Some((date, time.map(|(h, m, _)| u16::from(h) * 60 + u16::from(m))))
    }

    /// Past its day, or its time today, and not done.
    pub fn overdue(&self, now: i64, local: &TimeZone) -> bool {
        if self.done() {
            return false;
        }
        match self.component.get("DUE").and_then(When::from_property) {
            Some(when) if when.time.is_none() => when.date < wall(local, now).0,
            Some(when) => when.instant(local) < now,
            None => false,
        }
    }

    pub fn created(&self) -> String {
        self.component.text("CREATED")
    }

    pub fn draft(&self, local: &TimeZone) -> Draft {
        let due = self.due(local);
        Draft {
            title: self.title(),
            notes: self.component.text("DESCRIPTION"),
            due: due.map(|d| d.0),
            due_minute: due.and_then(|d| d.1),
            flagged: self.flagged(),
            repeat: Repeat::from_rule(
                &self
                    .component
                    .get("RRULE")
                    .map_or_else(String::new, |rule| rule.value.clone()),
            ),
        }
    }

    /// The component with the draft's changes; only what changed is rewritten.
    pub fn edited(&self, draft: &Draft, local: &TimeZone) -> Component {
        let before = self.draft(local);
        let mut c = self.component.clone();
        c.set_text("SUMMARY", draft.title.trim());
        c.set_text("DESCRIPTION", draft.notes.trim_end());
        let moved = draft.due != before.due || draft.due_minute != before.due_minute;
        if moved {
            set_due(&mut c, draft, local);
        }
        if moved || draft.repeat != before.repeat {
            set_repeat(&mut c, draft);
        }
        if draft.flagged != before.flagged {
            if draft.flagged {
                c.set("PRIORITY", "", "1");
            } else {
                c.remove("PRIORITY");
            }
        }
        touch(&mut c);
        c
    }

    /// The component ticked or unticked. Ticking a repeating task moves it to its next time.
    pub fn ticked(&self, done: bool, now: i64, local: &TimeZone) -> Component {
        let mut c = self.component.clone();
        if done {
            if let Some(next) = self.next_time(local) {
                let (params, value) = next.property();
                c.set("DUE", &params, &value);
                if c.get("DTSTART").is_some() {
                    c.set("DTSTART", &params, &value);
                }
            } else {
                c.set("STATUS", "", "COMPLETED");
                c.set("PERCENT-COMPLETE", "", "100");
                c.set("COMPLETED", "", &stamp(now));
            }
        } else {
            c.remove("STATUS");
            c.remove("PERCENT-COMPLETE");
            c.remove("COMPLETED");
        }
        touch(&mut c);
        c
    }

    fn next_time(&self, local: &TimeZone) -> Option<When> {
        let rule = self.component.get("RRULE")?.value.clone();
        // A rule that counts its times cannot be moved along without losing count.
        if rule.contains("COUNT=") {
            return None;
        }
        let due = self.component.get("DUE").and_then(When::from_property)?;
        let start = (due.date, due.time.unwrap_or_default());
        let next = recur::expand(
            start,
            &rule,
            &due.time_zone(local),
            due.date,
            due.date.plus_days(5 * 366),
        )
        .into_iter()
        .find(|at| *at > start)?;
        Some(When {
            date: next.0,
            time: due.time.map(|_| next.1),
            zone: due.zone,
        })
    }
}

fn set_due(c: &mut Component, draft: &Draft, local: &TimeZone) {
    // A start after the due date is not allowed, and no program here shows it.
    c.remove("DTSTART");
    let Some(date) = draft.due else {
        c.remove("DUE");
        set_alarm(c, None, "");
        return;
    };
    let when = match draft.due_minute {
        None => When::day(date),
        Some(minute) => {
            let at = instant(local, date, (minute / 60) as u8, (minute % 60) as u8, 0);
            let (date, time) = wall(&TimeZone::utc(), at);
            When {
                date,
                time: Some(time),
                zone: Zone::Utc,
            }
        }
    };
    let (params, value) = when.property();
    c.set("DUE", &params, &value);
    // A time to be done by is a time to be told; a day alone is not.
    if draft.due_minute.is_some() {
        if alarm_of(c).is_none() {
            // Alarms count from the start, so give it one at the due time.
            c.set("DTSTART", &params, &value);
            set_alarm(c, Some(0), draft.title.trim());
        } else {
            c.set("DTSTART", &params, &value);
        }
    } else {
        set_alarm(c, None, "");
    }
}

fn set_repeat(c: &mut Component, draft: &Draft) {
    let due = c.get("DUE").cloned();
    match due.filter(|_| draft.repeat != Repeat::Never) {
        Some(due) => {
            c.set("RRULE", "", draft.repeat.rule());
            // A rule is counted from a start.
            c.set("DTSTART", &due.params, &due.value);
        }
        None => c.remove("RRULE"),
    }
}

fn touch(c: &mut Component) {
    let now = stamp(glib::real_time() / 1_000_000);
    c.set("DTSTAMP", "", &now);
    c.set("LAST-MODIFIED", "", &now);
}

/// A new task.
pub fn create(draft: &Draft, local: &TimeZone) -> Component {
    let mut c = Component::new("VTODO");
    c.add("UID", "", &glib::uuid_string_random());
    c.set_text("SUMMARY", draft.title.trim());
    c.set_text("DESCRIPTION", draft.notes.trim_end());
    set_due(&mut c, draft, local);
    set_repeat(&mut c, draft);
    if draft.flagged {
        c.set("PRIORITY", "", "1");
    }
    c.add("CREATED", "", &stamp(glib::real_time() / 1_000_000));
    touch(&mut c);
    c
}

/// The open tasks in the order a list shows them: by due date (none last), flagged first within
/// a day, then as they were created.
pub fn sort(tasks: &mut [Task], local: &TimeZone) {
    tasks.sort_by_cached_key(|t| {
        let due = t
            .due(local)
            .map_or((i64::MAX, 0), |(d, m)| (d.number(), m.unwrap_or(0)));
        (t.done(), due, !t.flagged(), t.created(), t.uid())
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::when::zone_by_id;

    fn madrid() -> TimeZone {
        zone_by_id("Europe/Madrid").expect("tzdata")
    }

    fn task(body: &str) -> Task {
        read("l", &[format!("BEGIN:VTODO\nUID:t\n{body}END:VTODO\n")]).remove(0)
    }

    fn d(month: u8, day: u8) -> Date {
        Date::new(2027, month, day).unwrap()
    }

    #[test]
    fn a_new_task_due_at_a_time_reminds() {
        let draft = Draft {
            title: "Call".into(),
            due: Some(d(1, 4)),
            due_minute: Some(600),
            flagged: true,
            ..Draft::default()
        };
        let c = create(&draft, &madrid());
        assert_eq!(c.get("DUE").unwrap().value, "20270104T090000Z");
        assert_eq!(alarm_of(&c), Some(0));
        let back = read("l", &[c.serialize()]).remove(0);
        assert_eq!(back.draft(&madrid()), draft);
    }

    #[test]
    fn a_reminder_can_be_made_to_repeat() {
        let draft = Draft {
            title: "Bins".into(),
            due: Some(d(1, 4)),
            repeat: Repeat::Weekly,
            ..Draft::default()
        };
        let c = create(&draft, &madrid());
        assert_eq!(c.get("RRULE").unwrap().value, "FREQ=WEEKLY");
        // A rule is counted from a start.
        assert_eq!(c.get("DTSTART").unwrap().value, "20270104");
        let task = read("l", &[c.serialize()]).remove(0);
        assert_eq!(task.draft(&madrid()), draft);

        let moved = task.edited(
            &Draft {
                due: Some(d(1, 6)),
                ..draft.clone()
            },
            &madrid(),
        );
        assert_eq!(moved.get("RRULE").unwrap().value, "FREQ=WEEKLY");
        assert_eq!(moved.get("DTSTART").unwrap().value, "20270106");

        let once = task.edited(
            &Draft {
                repeat: Repeat::Never,
                ..draft.clone()
            },
            &madrid(),
        );
        assert!(once.get("RRULE").is_none());
    }

    #[test]
    fn a_rule_from_elsewhere_is_kept_and_none_stays_without_a_day() {
        let t = task("SUMMARY:x\nDUE;VALUE=DATE:20270104\nRRULE:FREQ=WEEKLY;BYDAY=MO,FR\n");
        let mut draft = t.draft(&madrid());
        draft.title = "y".into();
        let renamed = t.edited(&draft, &madrid());
        assert_eq!(
            renamed.get("RRULE").unwrap().value,
            "FREQ=WEEKLY;BYDAY=MO,FR"
        );

        let undated = create(
            &Draft {
                title: "x".into(),
                repeat: Repeat::Daily,
                ..Draft::default()
            },
            &madrid(),
        );
        assert!(undated.get("RRULE").is_none());
        draft.due = None;
        assert!(t.edited(&draft, &madrid()).get("RRULE").is_none());
    }

    #[test]
    fn ticking_and_unticking() {
        let t = task("SUMMARY:x\n");
        let done = Task {
            component: t.ticked(true, 0, &madrid()),
            ..t.clone()
        };
        assert!(done.done());
        let open = Task {
            component: done.ticked(false, 0, &madrid()),
            ..done
        };
        assert!(!open.done());
    }

    #[test]
    fn a_repeating_task_moves_on_instead_of_finishing() {
        let t = task("DUE;VALUE=DATE:20270104\nRRULE:FREQ=WEEKLY\n");
        let next = t.ticked(true, 0, &madrid());
        assert_eq!(next.get("DUE").unwrap().value, "20270111");
        assert!(next.get("STATUS").is_none());
    }

    #[test]
    fn a_day_is_overdue_only_when_it_is_over() {
        let t = task("DUE;VALUE=DATE:20270104\n");
        let noon = instant(&madrid(), d(1, 4), 12, 0, 0);
        assert!(!t.overdue(noon, &madrid()));
        assert!(t.overdue(noon + 86_400, &madrid()));
    }

    #[test]
    fn due_dates_come_first_and_done_last() {
        let mut tasks = vec![
            task("SUMMARY:none\n"),
            task("SUMMARY:done\nSTATUS:COMPLETED\nDUE;VALUE=DATE:20270101\n"),
            task("SUMMARY:later\nDUE;VALUE=DATE:20270201\n"),
            task("SUMMARY:soon\nDUE;VALUE=DATE:20270102\n"),
        ];
        sort(&mut tasks, &madrid());
        let titles: Vec<_> = tasks.iter().map(Task::title).collect();
        assert_eq!(titles, ["soon", "later", "none", "done"]);
    }
}
