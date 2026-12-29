//! One read for the clock's six visible weeks. No window, resident service or disk cache.
//! The parent sets a deadline. Neither the output nor errors contain account identifiers.
use std::process::ExitCode;

use calendario_core::OnDay;
use glib::TimeZone;
use nodalix_pim::date::Date;
use nodalix_pim::eds::{Eds, Kind, Source};
use nodalix_pim::event::{self, Event};
use nodalix_pim::when::When;
use std::cmp::Reverse;

const DAYS: usize = 42;
// Day index, minutes from/to, all-day flag and safe display text. A null title
// means busy. Empty is a public event without a title.
type Row = (usize, u16, u16, bool, Option<String>);

fn events(uid: &str, objects: &[String]) -> Vec<Event> {
    let mut entries = event::group(uid, objects);
    entries.retain(|entry| {
        !entry
            .master
            .as_ref()
            .is_some_and(|c| c.text("STATUS").eq_ignore_ascii_case("CANCELLED"))
    });
    entries
}

fn read(
    sources: &[Source],
    mut objects: impl FnMut(&str) -> Option<Vec<String>>,
    first: Date,
    zone: &TimeZone,
) -> (bool, Vec<Row>) {
    // Keep only the best 32 slots of each day, independently of source order.
    // Order matches Calendar's banners, start and descending end. Private
    // summaries play no part in the ordering, even for simultaneous events.
    type Slot = (bool, i64, Reverse<i64>, Option<String>, u16, u16, bool);
    let mut days: [Vec<Slot>; DAYS] = std::array::from_fn(|_| Vec::new());
    let last = first.plus_days(DAYS as i64 - 1);
    let mut partial = false;
    for source in sources.iter().filter(|s| s.shown) {
        let Some(items) = objects(&source.uid) else {
            partial = true;
            continue;
        };
        let entries = events(&source.uid, &items);
        drop(items);
        for entry in entries {
            // A changed instance must not reveal a private series, or vice versa.
            let busy = entry.master.iter().chain(&entry.overrides).any(|c| {
                let class = c.text("CLASS");
                !class.is_empty() && !class.eq_ignore_ascii_case("PUBLIC")
            });
            for item in entry.occurrences(first, last, zone) {
                let title = (!busy).then(|| display_title(&item.summary));
                let start = item.first.max(first).number() - first.number();
                let end = item.last.min(last).number() - first.number();
                for index in start..=end {
                    let slots = &mut days[index as usize];
                    let (from, to) = if item.all_day {
                        (0, 1440)
                    } else {
                        item.minutes(first.plus_days(index))
                    };
                    let slot = (
                        !item.is_banner(),
                        item.start,
                        Reverse(item.end),
                        title.clone(),
                        from,
                        to,
                        item.all_day,
                    );
                    let pos = slots.partition_point(|other| other <= &slot);
                    if slots.len() == 32 {
                        partial = true;
                        if pos == 32 {
                            continue;
                        }
                        slots.pop();
                    }
                    slots.insert(pos, slot);
                }
            }
        }
    }
    let rows = days
        .into_iter()
        .enumerate()
        .flat_map(|(index, slots)| {
            slots
                .into_iter()
                .map(move |(_, _, _, title, from, to, all_day)| (index, from, to, all_day, title))
        })
        .collect();
    (partial, rows)
}

fn display_title(text: &str) -> String {
    text.split_whitespace()
        .enumerate()
        .flat_map(|(i, word)| (i > 0).then_some(' ').into_iter().chain(word.chars()))
        .filter(|c| {
            !c.is_control() && !matches!(*c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(120)
        .collect()
}

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let Some(stamp) = args.next().and_then(|s| s.into_string().ok()) else {
        return ExitCode::FAILURE;
    };
    if stamp.len() != 8 || !stamp.bytes().all(|b| b.is_ascii_digit()) || args.next().is_some() {
        return ExitCode::FAILURE;
    }
    let Some(first) = When::parse(&stamp, None).map(|w| w.date) else {
        return ExitCode::FAILURE;
    };
    if first.plus_days(DAYS as i64 - 1).year > 9999 {
        return ExitCode::FAILURE;
    }
    let Ok(eds) = Eds::connect_once() else {
        return ExitCode::FAILURE;
    };
    let Ok(sources) = eds.sources(Kind::Events) else {
        return ExitCode::FAILURE;
    };
    let (partial, rows) = read(
        &sources,
        |uid| eds.objects(Kind::Events, uid).ok(),
        first,
        &TimeZone::local(),
    );
    if serde_json::to_writer(std::io::stdout().lock(), &(1, stamp, partial, rows)).is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first() -> Date {
        Date::new(2026, 12, 28).unwrap()
    }

    fn source() -> Source {
        Source::sample("local", "Personal", "#3283cf")
    }

    fn item(uid: &str, body: &str) -> String {
        format!("BEGIN:VEVENT\nUID:{uid}\nSUMMARY:Hello\n{body}\nEND:VEVENT\n")
    }

    #[test]
    fn hidden_sources_are_never_opened_and_partial_reads_keep_other_events() {
        let mut hidden = source();
        hidden.shown = false;
        hidden.uid = "hidden".into();
        let mut offline = source();
        offline.uid = "offline".into();
        let (partial, rows) = read(
            &[hidden, offline, source()],
            |uid| {
                assert_ne!(uid, "hidden");
                (uid == "local").then(|| {
                    vec![item(
                        "a",
                        "DTSTART:20261228T090000Z\nDTEND:20261228T100000Z",
                    )]
                })
            },
            first(),
            &TimeZone::utc(),
        );
        assert!(partial);
        assert_eq!(rows, vec![(0, 540, 600, false, Some("Hello".into()))]);
    }

    #[test]
    fn recurring_all_day_exclusions_and_midnight_are_shared_with_calendar() {
        let items = vec![
            item(
                "a",
                "DTSTART;VALUE=DATE:20261228\nRRULE:FREQ=DAILY;COUNT=3\nEXDATE;VALUE=DATE:20261229",
            ),
            item("b", "DTSTART:20261228T230000Z\nDTEND:20261230T000000Z"),
            item("c", "DTSTART:20261228T090000Z\nSTATUS:CANCELLED"),
        ];
        let (partial, rows) = read(
            &[source()],
            |_| Some(items.clone()),
            first(),
            &TimeZone::utc(),
        );
        assert!(!partial);
        assert_eq!(rows.len(), 4);
        for (day, start, end, all) in [
            (0, 0, 1440, true),
            (2, 0, 1440, true),
            (0, 1380, 1440, false),
            (1, 0, 1440, false),
        ] {
            assert!(rows.contains(&(day, start, end, all, Some("Hello".into()))));
        }
    }

    #[test]
    fn private_and_confidential_titles_do_not_leave_the_helper() {
        let items = vec![
            item("a", "DTSTART:20261228T110000Z\nCLASS:PRIVATE"),
            item("b", "DTSTART:20261228T120000Z\nCLASS:CONFIDENTIAL"),
        ];
        let (_, rows) = read(
            &[source()],
            |_| Some(items.clone()),
            first(),
            &TimeZone::utc(),
        );
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|r| r.4.is_none()));
        assert!(!serde_json::to_string(&rows).unwrap().contains("Hello"));
    }

    #[test]
    fn late_sources_can_displace_later_slots_but_never_fill_over_the_cap() {
        let mut second = source();
        second.uid = "second".into();
        let (partial, rows) = read(
            &[source(), second],
            |uid| {
                if uid == "second" {
                    Some(vec![item("early", "DTSTART:20261228T080000Z")])
                } else {
                    Some(
                        (0..32)
                            .map(|i| item(&i.to_string(), "DTSTART:20261228T130000Z"))
                            .collect(),
                    )
                }
            },
            first(),
            &TimeZone::utc(),
        );
        assert!(partial);
        assert_eq!(rows.len(), 32);
        assert_eq!(rows[0].1, 480);
        assert_eq!(rows[31].1, 780);
        assert_eq!(
            display_title(" Día\n\tde  \u{202e}prueba "),
            "Día de prueba"
        );
        assert_eq!(display_title(&"á".repeat(300)).chars().count(), 120);
    }

    #[test]
    fn crowded_days_do_not_displace_later_days_or_escape_the_six_weeks() {
        let mut items: Vec<_> = (0..35)
            .map(|i| item(&i.to_string(), "DTSTART;VALUE=DATE:20261228"))
            .collect();
        items.push(item(
            "long",
            "DTSTART;VALUE=DATE:20270207\nDTEND;VALUE=DATE:20270210",
        ));
        let (partial, rows) = read(
            &[source()],
            |_| Some(items.clone()),
            first(),
            &TimeZone::utc(),
        );
        assert!(partial);
        assert_eq!(rows.len(), 33);
        assert_eq!(rows.last().unwrap().0, 41);
    }
}
