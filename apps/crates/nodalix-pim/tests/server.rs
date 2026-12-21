//! Against a real Evolution Data Server. Needs one on the session bus and a home of its own:
//! `HOME=$(mktemp -d) dbus-run-session -- cargo test -p nodalix-pim -- --ignored`

use std::time::Duration;

use glib::TimeZone;
use nodalix_pim::date::Date;
use nodalix_pim::eds::{Eds, Kind};
use nodalix_pim::event::{self, Draft, Repeat};
use nodalix_pim::task;
use nodalix_pim::when::zone_by_id;

fn madrid() -> TimeZone {
    zone_by_id("Europe/Madrid").expect("tzdata")
}

fn d(day: u8) -> Date {
    Date::new(2027, 1, day).expect("a date")
}

fn new_source(eds: &Eds, kind: Kind, name: &str) -> String {
    let uid = eds.create_source(kind, name, "#e01b24").expect("created");
    for _ in 0..50 {
        if eds
            .sources(kind)
            .expect("sources")
            .iter()
            .any(|s| s.uid == uid)
        {
            return uid;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("the new source never showed up");
}

fn seen(eds: &Eds, calendar: &str) -> Vec<(u8, u16, String)> {
    let objects = eds.objects(Kind::Events, calendar).expect("listed");
    let mut out: Vec<_> = event::group(calendar, &objects)
        .iter()
        .flat_map(|e| e.occurrences(d(1), d(31), &madrid()))
        .map(|o| (o.first.day, o.start_minute, o.summary))
        .collect();
    out.sort();
    out
}

fn find(eds: &Eds, calendar: &str, day: u8) -> (event::Event, event::Occurrence) {
    let objects = eds.objects(Kind::Events, calendar).expect("listed");
    for e in event::group(calendar, &objects) {
        if let Some(o) = e.occurrences(d(day), d(day), &madrid()).pop() {
            return (e, o);
        }
    }
    panic!("nothing on day {day}");
}

#[test]
#[ignore = "needs Evolution Data Server on a session bus"]
fn a_series_is_made_changed_and_removed() {
    let eds = Eds::connect().expect("a calendar server");
    let calendar = new_source(&eds, Kind::Events, "Test");
    assert!(eds.writable(Kind::Events, &calendar).expect("opened"));

    let mut draft = Draft::new(d(4), Some(9 * 60));
    draft.summary = "Gym".into();
    draft.repeat = Repeat::Weekly;
    draft.alarm = Some(10);
    let new = event::create(&draft, &madrid());
    eds.create(Kind::Events, &calendar, &new.serialize())
        .expect("saved");
    let weekly = |day, title: &str| (day, 540, title.to_string());
    assert_eq!(
        seen(&eds, &calendar),
        [4, 11, 18, 25].map(|day| weekly(day, "Gym"))
    );

    // Move the second one only.
    let (series, second) = find(&eds, &calendar, 11);
    let mut change = series.draft(&second).expect("a draft");
    change.summary = "Swim".into();
    change.start = d(12);
    change.end = d(12);
    let one = event::edit_one(&series, &second, &change, &madrid()).expect("a change");
    eds.modify(Kind::Events, &calendar, &one.serialize(), true)
        .expect("saved");
    assert_eq!(
        seen(&eds, &calendar),
        [
            weekly(4, "Gym"),
            weekly(12, "Swim"),
            weekly(18, "Gym"),
            weekly(25, "Gym")
        ]
    );

    // Remove the third one only.
    let (series, third) = find(&eds, &calendar, 18);
    eds.remove(Kind::Events, &calendar, &series.uid, &third.rid)
        .expect("removed");
    assert_eq!(
        seen(&eds, &calendar),
        [weekly(4, "Gym"), weekly(12, "Swim"), weekly(25, "Gym")]
    );

    // Rename them all; the changed one keeps its own name and day.
    let (series, first) = find(&eds, &calendar, 4);
    let mut change = series.draft(&first).expect("a draft");
    change.summary = "Sport".into();
    let all = event::edit_all(&series, &first, &change, &madrid()).expect("a change");
    eds.modify(Kind::Events, &calendar, &all.serialize(), false)
        .expect("saved");
    assert_eq!(
        seen(&eds, &calendar),
        [weekly(4, "Sport"), weekly(12, "Swim"), weekly(25, "Sport")]
    );

    eds.remove(Kind::Events, &calendar, &series.uid, "")
        .expect("removed");
    assert_eq!(seen(&eds, &calendar), []);
    remove_source(&eds, Kind::Events, &calendar);
}

fn remove_source(eds: &Eds, kind: Kind, uid: &str) {
    let source = eds
        .sources(kind)
        .expect("sources")
        .into_iter()
        .find(|s| s.uid == uid)
        .expect("still there");
    eds.remove_source(&source).expect("removed");
}

#[test]
#[ignore = "needs Evolution Data Server on a session bus"]
fn a_task_is_added_ticked_and_removed() {
    let eds = Eds::connect().expect("a calendar server");
    let list = new_source(&eds, Kind::Tasks, "Compras");

    let draft = task::Draft {
        title: "Pan".into(),
        due: Some(d(4)),
        ..task::Draft::default()
    };
    let new = task::create(&draft, &madrid());
    eds.create(Kind::Tasks, &list, &new.serialize())
        .expect("saved");
    let read = |eds: &Eds| task::read(&list, &eds.objects(Kind::Tasks, &list).expect("listed"));
    let tasks = read(&eds);
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].draft(&madrid()), draft);

    let ticked = tasks[0].ticked(true, 1_800_000_000, &madrid());
    eds.modify(Kind::Tasks, &list, &ticked.serialize(), false)
        .expect("saved");
    assert!(read(&eds)[0].done());

    eds.remove(Kind::Tasks, &list, &tasks[0].uid(), "")
        .expect("removed");
    assert!(read(&eds).is_empty());

    let source = eds
        .sources(Kind::Tasks)
        .expect("sources")
        .into_iter()
        .find(|s| s.uid == list)
        .expect("still there");
    eds.set_name_and_color(Kind::Tasks, &source, "Casa", "#33d17a")
        .expect("renamed");
    std::thread::sleep(Duration::from_millis(500));
    assert!(eds
        .sources(Kind::Tasks)
        .expect("sources")
        .iter()
        .any(|s| s.uid == list && s.name == "Casa" && s.color == "#33d17a"));
    remove_source(&eds, Kind::Tasks, &list);
}
