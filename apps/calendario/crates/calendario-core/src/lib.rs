//! How the calendar's views are laid out.

use glib::TimeZone;
use nodalix_pim::date::Date;
use nodalix_pim::event::{Event, Occurrence};

/// The 42 days a month view shows, six weeks from the one holding the first of the month.
/// `first_weekday` is 0 for Monday.
pub fn month_grid(month: Date, first_weekday: u8) -> Vec<Date> {
    let first = Date { day: 1, ..month };
    let start = first.week_start(first_weekday);
    (0..42).map(|n| start.plus_days(n)).collect()
}

/// Every occurrence between two days, from all the events, in the order they are shown.
pub fn occurrences(events: &[Event], from: Date, to: Date, local: &TimeZone) -> Vec<Occurrence> {
    let mut all: Vec<Occurrence> = events
        .iter()
        .flat_map(|e| e.occurrences(from, to, local))
        .collect();
    all.sort_by(|a, b| {
        (!a.is_banner(), a.start, b.end, &a.summary).cmp(&(
            !b.is_banner(),
            b.start,
            a.end,
            &b.summary,
        ))
    });
    all
}

/// What an occurrence is on a given day.
pub trait OnDay {
    /// All day, or several days: shown across the top instead of at a time.
    fn is_banner(&self) -> bool;
    fn touches(&self, day: Date) -> bool;
    /// The minutes of `day` it covers.
    fn minutes(&self, day: Date) -> (u16, u16);
}

impl OnDay for Occurrence {
    fn is_banner(&self) -> bool {
        self.all_day || self.end - self.start >= 86_400
    }

    fn touches(&self, day: Date) -> bool {
        self.first <= day && day <= self.last
    }

    fn minutes(&self, day: Date) -> (u16, u16) {
        let from = if self.first < day {
            0
        } else {
            self.start_minute
        };
        let to = if self.last > day {
            1440
        } else {
            self.end_minute
        };
        (from, to.max(from))
    }
}

/// Where a timed event goes in a day column: which of how many side by side places.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub column: usize,
    pub columns: usize,
}

/// The shortest an event is drawn, in minutes, so that it can be read and clicked.
pub const SHORTEST: u16 = 30;

/// Gives events that overlap places next to each other. `spans` are `(from, to)` in minutes; the
/// answer is in the same order.
pub fn places(spans: &[(u16, u16)]) -> Vec<Place> {
    let end = |i: usize| spans[i].1.max(spans[i].0.saturating_add(SHORTEST));
    let mut order: Vec<usize> = (0..spans.len()).collect();
    order.sort_by_key(|&i| (spans[i].0, u16::MAX - end(i)));
    let mut out = vec![
        Place {
            column: 0,
            columns: 1
        };
        spans.len()
    ];
    // A cluster is a run of events each overlapping some other in it; its members share the width.
    let mut cluster: Vec<usize> = Vec::new();
    let mut free_at: Vec<u16> = Vec::new();
    let mut cluster_end = 0;
    let close = |cluster: &mut Vec<usize>, columns: usize, out: &mut Vec<Place>| {
        for i in cluster.drain(..) {
            out[i].columns = columns;
        }
    };
    for i in order {
        let from = spans[i].0;
        if from >= cluster_end {
            close(&mut cluster, free_at.len().max(1), &mut out);
            free_at.clear();
        }
        let column = match free_at.iter().position(|&t| t <= from) {
            Some(column) => {
                free_at[column] = end(i);
                column
            }
            None => {
                free_at.push(end(i));
                free_at.len() - 1
            }
        };
        out[i].column = column;
        cluster.push(i);
        cluster_end = cluster_end.max(end(i));
    }
    close(&mut cluster, free_at.len().max(1), &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodalix_pim::event::group;

    fn d(month: u8, day: u8) -> Date {
        Date::new(2027, month, day).unwrap()
    }

    #[test]
    fn a_month_starts_on_the_chosen_weekday() {
        let monday = month_grid(d(1, 15), 0);
        assert_eq!(monday.len(), 42);
        assert_eq!(monday[0], Date::new(2026, 12, 28).unwrap());
        assert_eq!(monday[4], d(1, 1));
        let sunday = month_grid(d(1, 15), 6);
        assert_eq!(sunday[0], Date::new(2026, 12, 27).unwrap());
    }

    #[test]
    fn overlapping_events_share_the_width() {
        let got = places(&[(540, 600), (570, 630), (600, 660), (700, 760)]);
        let got: Vec<_> = got.iter().map(|p| (p.column, p.columns)).collect();
        assert_eq!(got, [(0, 2), (1, 2), (0, 2), (0, 1)]);
    }

    #[test]
    fn short_events_still_take_room() {
        let got = places(&[(540, 540), (550, 560)]);
        assert!(got.iter().all(|p| p.columns == 2), "{got:?}");
    }

    #[test]
    fn banners_come_first_and_days_are_clipped() {
        let events = group(
            "c",
            &[
                "BEGIN:VEVENT\nUID:1\nSUMMARY:early\nDTSTART:20270104T060000Z\nDTEND:20270104T070000Z\nEND:VEVENT".into(),
                "BEGIN:VEVENT\nUID:2\nSUMMARY:trip\nDTSTART:20270103T200000Z\nDTEND:20270105T100000Z\nEND:VEVENT".into(),
            ],
        );
        let got = occurrences(&events, d(1, 1), d(1, 31), &TimeZone::utc());
        assert_eq!(got[0].summary, "trip");
        assert!(got[0].is_banner());
        assert_eq!(got[0].minutes(d(1, 3)), (1200, 1440));
        assert_eq!(got[0].minutes(d(1, 4)), (0, 1440));
        assert_eq!(got[0].minutes(d(1, 5)), (0, 600));
        assert!(got[1].touches(d(1, 4)) && !got[1].touches(d(1, 5)));
    }
}
