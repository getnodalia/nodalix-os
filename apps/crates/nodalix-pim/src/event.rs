//! Events: what a calendar holds, the days it shows them on, and how editing writes them back.

use std::collections::{BTreeMap, HashSet};

use glib::TimeZone;

use crate::date::Date;
use crate::ical::{self, Component};
use crate::recur::{self, Wall};
use crate::when::{instant, wall, When, Zone};

/// One event with all that belongs to its UID: the event itself (the "master" of a series) and
/// the occurrences that were changed on their own.
#[derive(Clone, Debug)]
pub struct Event {
    /// The calendar it is in.
    pub calendar: String,
    pub uid: String,
    pub master: Option<Component>,
    pub overrides: Vec<Component>,
}

/// One time something happens.
#[derive(Clone, Debug)]
pub struct Occurrence {
    pub calendar: String,
    pub uid: String,
    /// Which occurrence of a series this is, as the calendar server names it; empty for an event
    /// that happens once.
    pub rid: String,
    pub recurring: bool,
    pub summary: String,
    pub location: String,
    pub all_day: bool,
    /// Seconds since the epoch.
    pub start: i64,
    pub end: i64,
    /// The first and last day it touches on the clock here (both included).
    pub first: Date,
    pub last: Date,
    /// Minutes after midnight here, for timed ones.
    pub start_minute: u16,
    pub end_minute: u16,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    Never,
    Daily,
    Weekly,
    Monthly,
    Yearly,
    /// A rule written elsewhere that the menu cannot express; it is kept as it is.
    Custom(String),
}

impl Repeat {
    pub fn from_rule(rule: &str) -> Self {
        match rule {
            "" => Self::Never,
            "FREQ=DAILY" => Self::Daily,
            "FREQ=WEEKLY" => Self::Weekly,
            "FREQ=MONTHLY" => Self::Monthly,
            "FREQ=YEARLY" => Self::Yearly,
            other => Self::Custom(other.to_string()),
        }
    }

    pub fn rule(&self) -> &str {
        match self {
            Self::Never => "",
            Self::Daily => "FREQ=DAILY",
            Self::Weekly => "FREQ=WEEKLY",
            Self::Monthly => "FREQ=MONTHLY",
            Self::Yearly => "FREQ=YEARLY",
            Self::Custom(rule) => rule,
        }
    }
}

/// What the editor shows and changes. Dates and times are those of the clock here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub summary: String,
    pub location: String,
    pub notes: String,
    pub all_day: bool,
    pub start: Date,
    pub start_minute: u16,
    /// The last day, included.
    pub end: Date,
    pub end_minute: u16,
    pub repeat: Repeat,
    /// Minutes before the start to be reminded.
    pub alarm: Option<u32>,
}

impl Draft {
    /// A new event of an hour (or a whole day) on `day`.
    pub fn new(day: Date, start_minute: Option<u16>) -> Self {
        let begin = start_minute.unwrap_or(9 * 60).min(23 * 60 + 59);
        let end = u32::from(begin) + 60;
        Self {
            summary: String::new(),
            location: String::new(),
            notes: String::new(),
            all_day: start_minute.is_none(),
            start: day,
            start_minute: begin,
            end: if end >= 1440 { day.plus_days(1) } else { day },
            end_minute: (end % 1440) as u16,
            repeat: Repeat::Never,
            alarm: None,
        }
    }

    /// The event a line such as "Lunch friday at 14:00" stands for: without a day it is today at
    /// that time, and without either the whole of `picked`, the day being looked at.
    pub fn quick(text: &str, today: Date, picked: Date) -> Self {
        let read = crate::quick::quick(text, today);
        let mut draft = Self::new(read.due.unwrap_or(picked), read.due_minute);
        draft.summary = read.title;
        draft.repeat = read.repeat;
        draft
    }

    /// Keeps the end from being before the start.
    pub fn tidy(&mut self) {
        if self.end < self.start {
            self.end = self.start;
        }
        if !self.all_day && self.end == self.start && self.end_minute < self.start_minute {
            self.end_minute = self.start_minute;
        }
    }

    fn same_times(&self, other: &Self) -> bool {
        self.all_day == other.all_day
            && self.start == other.start
            && self.end == other.end
            && (self.all_day
                || (self.start_minute == other.start_minute && self.end_minute == other.end_minute))
    }
}

/// Groups the objects a calendar returned into events. Objects that are not events, or cannot be
/// read, are left out.
pub fn group(calendar: &str, objects: &[String]) -> Vec<Event> {
    let mut events: BTreeMap<String, Event> = BTreeMap::new();
    for object in objects {
        let Some(tree) = ical::parse(object) else {
            continue;
        };
        let mut found = Vec::new();
        tree.into_all("VEVENT", &mut found);
        for component in found {
            let uid = component.text("UID");
            if uid.is_empty() || start_of(&component).is_none() {
                continue;
            }
            let event = events.entry(uid.clone()).or_insert_with(|| Event {
                calendar: calendar.to_string(),
                uid,
                master: None,
                overrides: Vec::new(),
            });
            if component.get("RECURRENCE-ID").is_some() {
                event.overrides.push(component);
            } else {
                event.master = Some(component);
            }
        }
    }
    events.into_values().collect()
}

fn start_of(component: &Component) -> Option<When> {
    component.get("DTSTART").and_then(When::from_property)
}

/// How long it lasts: whole days for an all-day event, seconds otherwise.
fn length(component: &Component, start: &When, local: &TimeZone) -> i64 {
    let end = component.get("DTEND").and_then(When::from_property);
    let duration = component.get("DURATION").and_then(|d| seconds_of(&d.value));
    if start.time.is_none() {
        let days = match (end, duration) {
            (Some(end), _) => end.date.number() - start.date.number(),
            (None, Some(seconds)) => seconds / 86_400,
            (None, None) => 1,
        };
        days.max(1)
    } else {
        match (end, duration) {
            (Some(end), _) => end.instant(local) - start.instant(local),
            (None, Some(seconds)) => seconds,
            (None, None) => 0,
        }
        .max(0)
    }
}

/// An RFC 5545 duration (`-PT10M`, `P1DT2H`, `P2W`) in seconds.
pub fn seconds_of(value: &str) -> Option<i64> {
    let (sign, rest) = match value.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, value.strip_prefix('+').unwrap_or(value)),
    };
    let rest = rest.strip_prefix('P')?;
    let mut total: i64 = 0;
    let mut number: i64 = 0;
    for c in rest.chars() {
        if let Some(digit) = c.to_digit(10) {
            number = number.checked_mul(10)?.checked_add(i64::from(digit))?;
            continue;
        }
        let unit = match c {
            'W' => 604_800,
            'D' => 86_400,
            'H' => 3_600,
            'M' => 60,
            'S' => 1,
            'T' => continue,
            _ => return None,
        };
        total = total.checked_add(number.checked_mul(unit)?)?;
        number = 0;
    }
    Some(sign * total)
}

/// `when` as the wall clock of `zone` shows it, which is how a series names its occurrences.
fn wall_in(when: &When, zone: &TimeZone, local: &TimeZone) -> Wall {
    match when.zone {
        Zone::Floating => (when.date, when.time.unwrap_or_default()),
        _ => wall(zone, when.instant(local)),
    }
}

/// The values of `EXDATE` or `RDATE`, each of which may list several.
fn listed<'a>(component: &'a Component, name: &'a str) -> impl Iterator<Item = When> + 'a {
    component.all(name).flat_map(|p| {
        p.value
            .split(',')
            .filter_map(|v| When::parse(v, p.param("TZID")))
    })
}

fn rid_text((date, (h, m, s)): Wall, all_day: bool, utc: bool) -> String {
    let day = format!("{:04}{:02}{:02}", date.year, date.month, date.day);
    if all_day {
        day
    } else {
        let z = if utc { "Z" } else { "" };
        format!("{day}T{h:02}{m:02}{s:02}{z}")
    }
}

impl Event {
    fn occurrence(
        &self,
        component: &Component,
        start: &When,
        length: i64,
        rid: String,
        local: &TimeZone,
    ) -> Occurrence {
        let all_day = start.time.is_none();
        let begin = start.instant(local);
        let (end, first, last, start_minute, end_minute) = if all_day {
            let first = start.date;
            let last = first.plus_days(length - 1);
            let after = instant(local, last.plus_days(1), 0, 0, 0);
            (after, first, last, 0, 0)
        } else {
            let end = begin + length;
            let (first, (h, m, _)) = wall(local, begin);
            let (mut last, (eh, em, _)) = wall(local, end);
            let mut end_minute = u16::from(eh) * 60 + u16::from(em);
            // Ending at midnight is ending the day before.
            if end_minute == 0 && last > first {
                last = last.plus_days(-1);
                end_minute = 1440;
            }
            (
                end,
                first,
                last,
                u16::from(h) * 60 + u16::from(m),
                end_minute,
            )
        };
        Occurrence {
            calendar: self.calendar.clone(),
            uid: self.uid.clone(),
            rid,
            recurring: !self.overrides.is_empty() || self.master.as_ref().is_some_and(is_recurring),
            summary: component.text("SUMMARY"),
            location: component.text("LOCATION"),
            all_day,
            start: begin,
            end,
            first,
            last,
            start_minute,
            end_minute,
        }
    }

    /// Every time it happens that touches the days from `from` to `to`.
    pub fn occurrences(&self, from: Date, to: Date, local: &TimeZone) -> Vec<Occurrence> {
        let mut out = Vec::new();
        let mut replaced = HashSet::new();
        let master_start = self.master.as_ref().and_then(start_of);
        let zone = master_start
            .as_ref()
            .map_or_else(|| local.clone(), |s| s.time_zone(local));
        for changed in &self.overrides {
            let Some(rid) = changed.get("RECURRENCE-ID").and_then(When::from_property) else {
                continue;
            };
            replaced.insert(wall_in(&rid, &zone, local));
            if changed.text("STATUS").eq_ignore_ascii_case("CANCELLED") {
                continue;
            }
            if let Some(start) = start_of(changed) {
                let length = length(changed, &start, local);
                let value = changed.get("RECURRENCE-ID").map(|p| p.value.clone());
                out.push(self.occurrence(
                    changed,
                    &start,
                    length,
                    value.unwrap_or_default(),
                    local,
                ));
            }
        }
        if let (Some(master), Some(start)) = (self.master.as_ref(), master_start) {
            let length = length(master, &start, local);
            let span_days = if start.time.is_none() {
                length
            } else {
                length / 86_400 + 1
            };
            let first: Wall = (start.date, start.time.unwrap_or_default());
            let recurring = is_recurring(master);
            let starts = if recurring {
                // A day of slack on each side for the distance between the zones.
                let search_from = from.plus_days(-span_days - 1);
                let search_to = to.plus_days(1);
                let mut starts = match master.get("RRULE") {
                    Some(rule) => recur::expand(first, &rule.value, &zone, search_from, search_to),
                    None => vec![first],
                };
                starts.extend(
                    listed(master, "RDATE")
                        .map(|w| wall_in(&w, &zone, local))
                        .filter(|(d, _)| *d >= search_from && *d <= search_to),
                );
                let excluded: HashSet<Wall> = listed(master, "EXDATE")
                    .map(|w| wall_in(&w, &zone, local))
                    .collect();
                starts.retain(|s| {
                    !excluded.contains(s)
                        && !replaced.contains(s)
                        // An all-day exclusion may be written with or without a time.
                        && !(start.time.is_none() && excluded.iter().any(|x| x.0 == s.0))
                });
                starts.sort_unstable();
                starts.dedup();
                starts
            } else {
                vec![first]
            };
            for at in starts {
                let when = When {
                    date: at.0,
                    time: start.time.map(|_| at.1),
                    zone: start.zone.clone(),
                };
                let rid = if recurring {
                    rid_text(at, start.time.is_none(), start.zone == Zone::Utc)
                } else {
                    String::new()
                };
                out.push(self.occurrence(master, &when, length, rid, local));
            }
        }
        out.retain(|o| o.first <= to && o.last >= from);
        out.sort_by(|a, b| (a.first, a.start, &a.summary).cmp(&(b.first, b.start, &b.summary)));
        out
    }

    /// The component that describes this occurrence: its own if it was changed, else the master.
    pub fn component(&self, rid: &str) -> Option<&Component> {
        self.overrides
            .iter()
            .find(|c| c.get("RECURRENCE-ID").is_some_and(|p| p.value == rid))
            .or(self.master.as_ref())
    }

    /// What the editor shows for this occurrence.
    pub fn draft(&self, occurrence: &Occurrence) -> Option<Draft> {
        let component = self.component(&occurrence.rid)?;
        let rule = self
            .master
            .as_ref()
            .and_then(|m| m.get("RRULE"))
            .map_or("", |p| p.value.as_str());
        Some(Draft {
            summary: component.text("SUMMARY"),
            location: component.text("LOCATION"),
            notes: component.text("DESCRIPTION"),
            all_day: occurrence.all_day,
            start: occurrence.first,
            start_minute: occurrence.start_minute,
            end: if occurrence.end_minute == 1440 {
                occurrence.last.plus_days(1)
            } else {
                occurrence.last
            },
            end_minute: occurrence.end_minute % 1440,
            repeat: Repeat::from_rule(rule),
            alarm: alarm_of(component),
        })
    }
}

fn is_recurring(component: &Component) -> bool {
    component.get("RRULE").is_some() || component.get("RDATE").is_some()
}

/// Minutes before the start of the first reminder that is counted from the start.
pub fn alarm_of(component: &Component) -> Option<u32> {
    component
        .children
        .iter()
        .filter(|c| c.name == "VALARM")
        .filter_map(|a| a.get("TRIGGER"))
        .filter(|t| t.param("RELATED").is_none_or(|r| r == "START"))
        .filter_map(|t| seconds_of(&t.value))
        .find(|s| *s <= 0)
        .and_then(|s| u32::try_from(-s / 60).ok())
}

pub fn set_alarm(component: &mut Component, minutes: Option<u32>, title: &str) {
    component.children.retain(|c| c.name != "VALARM");
    if let Some(minutes) = minutes {
        let mut alarm = Component::new("VALARM");
        alarm.add("ACTION", "", "DISPLAY");
        alarm.add("DESCRIPTION", "", &ical::escape(title));
        alarm.add("TRIGGER", "", &format!("-PT{minutes}M"));
        component.children.push(alarm);
    }
}

/// A moment in UTC as iCalendar writes it.
pub fn stamp(instant: i64) -> String {
    let (date, (h, m, s)) = wall(&TimeZone::utc(), instant);
    rid_text((date, (h, m, s)), false, true)
}

/// Writes the draft's times. `written` is the zone the event was written in before, which is
/// kept; a new series is written in the zone here (so that it follows its clock changes) and a
/// single event in UTC (which every program reads alike).
fn set_times(component: &mut Component, draft: &Draft, written: Option<&Zone>, local: &TimeZone) {
    component.remove("DURATION");
    if draft.all_day {
        let (params, value) = When::day(draft.start).property();
        component.set("DTSTART", &params, &value);
        let (params, value) = When::day(draft.end.plus_days(1)).property();
        component.set("DTEND", &params, &value);
        return;
    }
    let here = local.identifier().to_string();
    let zone = match written {
        Some(zone @ Zone::Named(_)) => zone.clone(),
        _ if draft.repeat != Repeat::Never && here.contains('/') => Zone::Named(here),
        _ => Zone::Utc,
    };
    for (name, day, minute) in [
        ("DTSTART", draft.start, draft.start_minute),
        ("DTEND", draft.end, draft.end_minute),
    ] {
        let at = instant(local, day, (minute / 60) as u8, (minute % 60) as u8, 0);
        let target = When {
            date: draft.start,
            time: Some((0, 0, 0)),
            zone: zone.clone(),
        }
        .time_zone(local);
        let (date, time) = wall(&target, at);
        let (params, value) = When {
            date,
            time: Some(time),
            zone: zone.clone(),
        }
        .property();
        component.set(name, &params, &value);
    }
}

fn set_texts(component: &mut Component, draft: &Draft) {
    component.set_text("SUMMARY", draft.summary.trim());
    component.set_text("LOCATION", draft.location.trim());
    component.set_text("DESCRIPTION", draft.notes.trim_end());
}

fn touch(component: &mut Component) {
    let now = stamp(glib::real_time() / 1_000_000);
    component.set("DTSTAMP", "", &now);
    component.set("LAST-MODIFIED", "", &now);
}

/// A new event.
pub fn create(draft: &Draft, local: &TimeZone) -> Component {
    let mut event = Component::new("VEVENT");
    event.add("UID", "", &glib::uuid_string_random());
    set_texts(&mut event, draft);
    set_times(&mut event, draft, None, local);
    if draft.repeat != Repeat::Never {
        event.set("RRULE", "", draft.repeat.rule());
    }
    set_alarm(&mut event, draft.alarm, draft.summary.trim());
    touch(&mut event);
    event
}

/// A change to one occurrence only: the component to hand to the server as an override.
pub fn edit_one(
    event: &Event,
    occurrence: &Occurrence,
    draft: &Draft,
    local: &TimeZone,
) -> Option<Component> {
    let master = event.master.as_ref();
    let mut changed = event.component(&occurrence.rid)?.clone();
    let written = start_of(&changed)?;
    let before = event.draft(occurrence)?;
    if changed.get("RECURRENCE-ID").is_none() {
        let series = start_of(master?)?;
        let tzid = match &series.zone {
            Zone::Named(id) => Some(id.as_str()),
            _ => None,
        };
        let name = When::parse(&occurrence.rid, tzid)?;
        let (params, value) = name.property();
        changed.set("RECURRENCE-ID", &params, &value);
        // Its own start is this occurrence's, not the first of the series.
        set_times(&mut changed, &before, Some(&written.zone), local);
    }
    changed.remove("RRULE");
    changed.remove("RDATE");
    changed.remove("EXDATE");
    set_texts(&mut changed, draft);
    if !draft.same_times(&before) {
        let mut once = draft.clone();
        once.repeat = Repeat::Never;
        set_times(&mut changed, &once, Some(&written.zone), local);
    }
    if draft.alarm != before.alarm {
        set_alarm(&mut changed, draft.alarm, draft.summary.trim());
    }
    touch(&mut changed);
    Some(changed)
}

/// A change to the whole event (the whole series if it repeats), made from one occurrence of it:
/// moving that occurrence moves every one by as much.
pub fn edit_all(
    event: &Event,
    occurrence: &Occurrence,
    draft: &Draft,
    local: &TimeZone,
) -> Option<Component> {
    let mut master = event
        .master
        .clone()
        .or_else(|| event.component(&occurrence.rid).cloned())?;
    master.remove("RECURRENCE-ID");
    let written = start_of(&master)?;
    let before = event.draft(occurrence)?;
    set_texts(&mut master, draft);
    if draft.repeat != before.repeat {
        if draft.repeat == Repeat::Never {
            master.remove("RRULE");
            master.remove("RDATE");
            master.remove("EXDATE");
        } else {
            master.set("RRULE", "", draft.repeat.rule());
        }
    }
    if !draft.same_times(&before) || draft.repeat != before.repeat {
        let mut series = draft.clone();
        let recurring = is_recurring(&master);
        if recurring {
            // The series keeps its first day, moved by as much as this occurrence was.
            let first = written.in_zone(local).0;
            let moved = draft.start.number() - before.start.number();
            let days = draft.end.number() - draft.start.number();
            series.start = first.plus_days(moved);
            series.end = series.start.plus_days(days);
            if moved != 0 {
                retarget_weekday(&mut master, series.start);
                master.remove("EXDATE");
            }
        }
        set_times(&mut master, &series, Some(&written.zone), local);
    }
    if draft.alarm != before.alarm {
        set_alarm(&mut master, draft.alarm, draft.summary.trim());
    }
    touch(&mut master);
    Some(master)
}

/// "Every week on Monday" moved to a Tuesday is every week on Tuesday.
fn retarget_weekday(master: &mut Component, start: Date) {
    const DAYS: [&str; 7] = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];
    let Some(rule) = master.get("RRULE").map(|p| p.value.clone()) else {
        return;
    };
    if !rule.contains("FREQ=WEEKLY") {
        return;
    }
    let changed: Vec<String> = rule
        .split(';')
        .map(|part| match part.strip_prefix("BYDAY=") {
            Some(days) if !days.contains(',') => {
                format!("BYDAY={}", DAYS[usize::from(start.weekday())])
            }
            _ => part.to_string(),
        })
        .collect();
    master.set("RRULE", "", &changed.join(";"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::when::zone_by_id;

    fn madrid() -> TimeZone {
        zone_by_id("Europe/Madrid").expect("tzdata")
    }

    fn d(month: u8, day: u8) -> Date {
        Date::new(2027, month, day).unwrap()
    }

    fn event(objects: &[&str]) -> Event {
        let objects: Vec<String> = objects.iter().map(|s| s.to_string()).collect();
        group("cal", &objects).remove(0)
    }

    const WEEKLY: &str = "BEGIN:VEVENT\nUID:w\nSUMMARY:Gym\nDTSTART;TZID=Europe/Madrid:20270104T090000\nDTEND;TZID=Europe/Madrid:20270104T100000\nRRULE:FREQ=WEEKLY\nEXDATE:20270118T090000\nBEGIN:VALARM\nACTION:DISPLAY\nTRIGGER:-PT10M\nEND:VALARM\nEND:VEVENT\n";
    const MOVED: &str = "BEGIN:VEVENT\nUID:w\nSUMMARY:Swim\nRECURRENCE-ID;TZID=Europe/Madrid:20270111T090000\nDTSTART;TZID=Europe/Madrid:20270112T110000\nDTEND;TZID=Europe/Madrid:20270112T120000\nEND:VEVENT\n";

    #[test]
    fn a_typed_line_becomes_an_event() {
        let today = d(1, 4);
        let picked = d(1, 20);
        let typed = |text| Draft::quick(text, today, picked);

        let lunch = typed("Comida con Ana mañana a las 14:00");
        assert_eq!(lunch.summary, "Comida con Ana");
        assert_eq!(
            (lunch.all_day, lunch.start, lunch.start_minute),
            (false, d(1, 5), 840)
        );
        assert_eq!((lunch.end, lunch.end_minute), (d(1, 5), 900));

        // A time alone is today; neither day nor time is the whole of the day looked at.
        assert_eq!(typed("Call 18:30").start, today);
        let fair = typed("Feria");
        assert_eq!((fair.all_day, fair.start, fair.end), (true, picked, picked));

        let gym = typed("Gym every friday");
        assert_eq!((gym.repeat, gym.start), (Repeat::Weekly, d(1, 8)));
        assert!(gym.all_day);
    }

    #[test]
    fn a_series_with_a_hole_and_a_moved_one() {
        let e = event(&[WEEKLY, MOVED]);
        let got = e.occurrences(d(1, 1), d(1, 31), &madrid());
        let seen: Vec<_> = got
            .iter()
            .map(|o| (o.first.day, o.start_minute, o.summary.as_str()))
            .collect();
        assert_eq!(seen, [(4, 540, "Gym"), (12, 660, "Swim"), (25, 540, "Gym")]);
        assert_eq!(got[0].rid, "20270104T090000");
        assert_eq!(got[1].rid, "20270111T090000");
        assert!(got.iter().all(|o| o.recurring));
    }

    #[test]
    fn nine_stays_nine_through_the_clock_change() {
        let e = event(&[WEEKLY]);
        let got = e.occurrences(d(3, 22), d(4, 5), &madrid());
        assert!(got.iter().all(|o| o.start_minute == 540), "{got:?}");
        assert_eq!(got[1].start - got[0].start, 7 * 86_400 - 3600);
    }

    #[test]
    fn all_day_events_cover_their_days() {
        let e = event(&[
            "BEGIN:VEVENT\nUID:a\nDTSTART;VALUE=DATE:20270108\nDTEND;VALUE=DATE:20270111\nEND:VEVENT\n",
        ]);
        let got = e.occurrences(d(1, 10), d(1, 20), &madrid());
        assert_eq!((got[0].first, got[0].last), (d(1, 8), d(1, 10)));
        assert!(e.occurrences(d(1, 11), d(1, 20), &madrid()).is_empty());
        let draft = e.draft(&got[0]).unwrap();
        assert_eq!((draft.start, draft.end), (d(1, 8), d(1, 10)));
    }

    #[test]
    fn a_new_single_event_is_written_in_utc_and_a_series_in_the_zone() {
        let mut draft = Draft::new(d(1, 4), Some(9 * 60));
        draft.summary = "Dentist, Ana".into();
        draft.alarm = Some(30);
        let once = create(&draft, &madrid());
        assert_eq!(once.get("DTSTART").unwrap().value, "20270104T080000Z");
        assert_eq!(once.text("SUMMARY"), "Dentist, Ana");
        assert_eq!(alarm_of(&once), Some(30));
        draft.repeat = Repeat::Weekly;
        let series = create(&draft, &madrid());
        assert_eq!(series.get("DTSTART").unwrap().params, "TZID=Europe/Madrid");
        assert_eq!(series.get("DTSTART").unwrap().value, "20270104T090000");
        // Read back, the draft is the same.
        let back = event(&[&series.serialize()]);
        let first = back.occurrences(d(1, 4), d(1, 4), &madrid()).remove(0);
        assert_eq!(back.draft(&first).unwrap(), draft);
    }

    #[test]
    fn changing_one_occurrence_names_it() {
        let e = event(&[WEEKLY]);
        let third = e.occurrences(d(1, 25), d(1, 25), &madrid()).remove(0);
        let mut draft = e.draft(&third).unwrap();
        draft.summary = "Longer".into();
        let changed = edit_one(&e, &third, &draft, &madrid()).unwrap();
        assert!(changed.get("RRULE").is_none());
        assert_eq!(
            changed.get("RECURRENCE-ID").unwrap().value,
            "20270125T090000"
        );
        assert_eq!(changed.get("DTSTART").unwrap().value, "20270125T090000");
        assert_eq!(changed.get("DTEND").unwrap().value, "20270125T100000");
    }

    #[test]
    fn moving_the_series_keeps_its_first_week() {
        let e = event(&[WEEKLY]);
        let third = e.occurrences(d(1, 25), d(1, 25), &madrid()).remove(0);
        let mut draft = e.draft(&third).unwrap();
        draft.start = d(1, 26);
        draft.end = d(1, 26);
        draft.start_minute = 600;
        draft.end_minute = 660;
        let master = edit_all(&e, &third, &draft, &madrid()).unwrap();
        assert_eq!(master.get("DTSTART").unwrap().value, "20270105T100000");
        assert_eq!(master.get("DTEND").unwrap().value, "20270105T110000");
        assert_eq!(master.get("RRULE").unwrap().value, "FREQ=WEEKLY");
    }

    #[test]
    fn renaming_leaves_times_and_alarms_alone() {
        let e = event(&[WEEKLY]);
        let third = e.occurrences(d(1, 25), d(1, 25), &madrid()).remove(0);
        let mut draft = e.draft(&third).unwrap();
        draft.summary = "Run".into();
        let master = edit_all(&e, &third, &draft, &madrid()).unwrap();
        assert_eq!(master.get("DTSTART").unwrap().value, "20270104T090000");
        assert_eq!(master.get("EXDATE").unwrap().value, "20270118T090000");
        assert_eq!(alarm_of(&master), Some(10));
    }

    #[test]
    fn durations() {
        assert_eq!(seconds_of("-PT10M"), Some(-600));
        assert_eq!(seconds_of("P1DT2H"), Some(93_600));
        assert_eq!(seconds_of("P2W"), Some(1_209_600));
        assert_eq!(seconds_of("tomorrow"), None);
        assert_eq!(seconds_of("P99999999999999999999D"), None);
    }
}
