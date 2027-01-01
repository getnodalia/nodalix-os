//! The window driven as a person would, without a display or a calendar server.

use std::cell::RefCell;
use std::rc::Rc;

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use glib::TimeZone;
use nodalix_base::dates::long_date;
use nodalix_base::Settings;
use nodalix_nui::{ui, Screen, Shell};
use nodalix_pim::date::Date;
use nodalix_pim::eds::{Snapshot, Source};
use nodalix_pim::when;

use crate::app::{Calendar, Command, Mode};
use crate::i18n::tr;
use crate::store::{Event, Job};
use crate::week::HOUR;

struct State {
    calendar: Calendar,
    shell: Option<Shell>,
}

type Window = Harness<'static, State>;
type Sent = Rc<RefCell<Vec<Job>>>;

fn today() -> Date {
    when::today(&TimeZone::utc())
}

fn stamp(day: Date) -> String {
    format!("{:04}{:02}{:02}", day.year, day.month, day.day)
}

fn item(uid: &str, title: &str, rest: &str) -> String {
    format!("BEGIN:VEVENT\nUID:{uid}\nSUMMARY:{title}\n{rest}END:VEVENT\n")
}

fn timed(uid: &str, title: &str, from: &str, to: &str, rest: &str) -> String {
    let day = stamp(today());
    item(
        uid,
        title,
        &format!("DTSTART:{day}T{from}00Z\nDTEND:{day}T{to}00Z\n{rest}"),
    )
}

/// A calendar of one's own, with a meeting and a weekly gym today, and one that is only read.
fn sample() -> Snapshot {
    let day = stamp(today());
    let mut holidays = Source::sample("holidays", "Holidays", "#e01b24");
    holidays.removable = false;
    let mut personal = Source::sample("system-calendar", "Personal", "#3584e4");
    personal.removable = true;
    Snapshot {
        sources: vec![personal, holidays],
        objects: vec![
            (
                "system-calendar".into(),
                vec![
                    timed("a", "Standup", "1000", "1100", "LOCATION:Room 2\n"),
                    timed("b", "Gym", "1800", "1900", "RRULE:FREQ=WEEKLY\n"),
                ],
            ),
            (
                "holidays".into(),
                vec![item("h", "Holiday", &format!("DTSTART;VALUE=DATE:{day}\n"))],
            ),
        ],
        writable: ["system-calendar".to_string()].into(),
        errors: Vec::new(),
    }
}

fn window_with(snapshot: Snapshot) -> (Window, Sent) {
    build_window(Some(snapshot))
}

fn build_window(snapshot: Option<Snapshot>) -> (Window, Sent) {
    let sent = Sent::default();
    let jobs = sent.clone();
    static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let settings = std::env::temp_dir().join(format!(
        "nodalix-calendar-test-{}-{count}",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&settings);
    let mut calendar = Calendar::with(
        Box::new(move |job| jobs.borrow_mut().push(job)),
        TimeZone::utc(),
        Settings::at(settings),
    );
    if let Some(snapshot) = snapshot {
        calendar.handle(Event::Loaded(Box::new(snapshot)));
    }
    let state = State {
        calendar,
        shell: None,
    };
    let mut harness = Harness::builder()
        .with_size([1100.0, 720.0])
        .build_ui_state(
            |ui, state: &mut State| {
                let shell = state
                    .shell
                    .get_or_insert_with(|| Shell::detached(ui.ctx().clone()));
                state.calendar.ui(ui, shell);
            },
            state,
        );
    settle(&mut harness);
    (harness, sent)
}

fn window() -> (Window, Sent) {
    window_with(sample())
}

#[test]
fn clock_requests_visit_a_day_without_importing_files_or_changing_the_preference() {
    let (mut window, sent) = window();
    let state = window.state_mut();
    let shell = state.shell.as_mut().unwrap();
    let before = sent.borrow().len();
    let requested = Date::new(2028, 2, 29).unwrap();
    // The second launch is sent through org.freedesktop.Application.Open.
    use gio::prelude::FileExt;
    let uri = gio::File::for_commandline_arg("nodalix-calendar:day/20280229").uri();
    let forwarded = nodalix_nui::desktop::absolute(&uri);
    assert_eq!(forwarded, "nodalix-calendar:day/20280229");
    state.calendar.open(&[forwarded], shell);
    assert_eq!(state.calendar.date, requested);
    assert_eq!(state.calendar.mode, Mode::Day);
    for bad in [
        "20270229",
        "20280229T100000",
        "--help",
        " 2028022",
        "20281301",
    ] {
        state
            .calendar
            .open(&[format!("nodalix-calendar:day/{bad}")], shell);
        assert_eq!(state.calendar.date, requested);
        assert!(crate::app::day_argument(bad).is_none());
    }
    assert_eq!(sent.borrow().len(), before);
    settle(&mut window);
    assert_eq!(window.state().calendar.date, requested);
}

fn clock(window: &mut Window, target: &str) {
    use gio::prelude::FileExt;
    let uri = gio::File::for_commandline_arg(format!("nodalix-calendar:{target}")).uri();
    let state = window.state_mut();
    let shell = state.shell.as_mut().unwrap();
    state
        .calendar
        .open(&[nodalix_nui::desktop::absolute(&uri)], shell);
    settle(window);
}

#[test]
fn the_clock_waits_for_calendars_and_leaves_an_existing_draft_alone() {
    let (mut window, sent) = build_window(None);
    clock(&mut window, "new/20280229");
    assert_eq!(
        window.state().calendar.date,
        Date::new(2028, 2, 29).unwrap()
    );
    assert!(!shows(&window, tr("Title")));
    window
        .state_mut()
        .calendar
        .handle(Event::Loaded(Box::new(sample())));
    settle(&mut window);
    assert!(shows(&window, tr("Title")));
    type_text(&mut window, "Flight review");
    clock(&mut window, "new/20280301");
    clock(&mut window, "day/20280401");
    assert_eq!(
        window.state().calendar.date,
        Date::new(2028, 2, 29).unwrap()
    );
    assert!(sent.borrow().is_empty());
    press(&mut window, ui::Modifiers::NONE, ui::Key::Enter);
    assert!(matches!(
        &sent.borrow()[..],
        [Job::Create { component, .. }] if component.contains("SUMMARY:Flight review")
            && component.contains("20280229T090000")
    ));
}

#[test]
fn the_clock_never_imports_a_bad_request_and_cancel_writes_nothing() {
    let (mut window, sent) = window();
    let before = window.state().calendar.date;
    for target in ["new/20270229", "new/20270102.ics", "other/20270201"] {
        clock(&mut window, target);
        assert_eq!(window.state().calendar.date, before);
    }
    clock(&mut window, "new/20270103");
    assert_eq!(window.state().calendar.date, Date::new(2027, 1, 3).unwrap());
    type_text(&mut window, "Discard me");
    click(&mut window, tr("Cancel"));
    assert!(!shows(&window, tr("Title")));
    assert!(sent.borrow().is_empty());
}

#[test]
fn a_newer_visit_supersedes_a_pending_draft() {
    let (mut window, sent) = build_window(None);
    clock(&mut window, "new/20270103");
    clock(&mut window, "day/20270105");
    window
        .state_mut()
        .calendar
        .handle(Event::Loaded(Box::new(sample())));
    settle(&mut window);
    assert_eq!(window.state().calendar.date, Date::new(2027, 1, 5).unwrap());
    assert!(!shows(&window, tr("Title")));
    assert!(sent.borrow().is_empty());
}

fn settle(harness: &mut Window) {
    for _ in 0..6 {
        harness.step();
    }
}

fn click(harness: &mut Window, label: &str) {
    harness.get_by_label(label).click();
    settle(harness);
}

/// The last thing with a name: the control of a row, after the row's own words.
fn click_last(harness: &mut Window, label: &str) {
    harness.get_all_by_label(label).last().expect(label).click();
    settle(harness);
}

/// Of an event that repeats, the one of the first day shown.
fn click_first(harness: &mut Window, label: &str) {
    harness.get_all_by_label(label).next().expect(label).click();
    settle(harness);
}

fn press(harness: &mut Window, modifiers: ui::Modifiers, key: ui::Key) {
    harness.key_press_modifiers(modifiers, key);
    settle(harness);
}

fn type_text(harness: &mut Window, text: &str) {
    harness.event(ui::Event::Text(text.into()));
    settle(harness);
}

fn shows(harness: &Window, label: &str) -> bool {
    harness.query_all_by_label(label).next().is_some()
}

fn command(harness: &mut Window, command: Command) {
    let ctx = harness.ctx.clone();
    harness.state_mut().calendar.run(&ctx, command);
    settle(harness);
}

#[test]
fn an_event_is_opened_changed_and_deleted() {
    let (mut harness, sent) = window();
    click(&mut harness, "10:00 Standup");
    assert!(shows(&harness, tr("Event")));
    // The title takes what is typed once it is reached.
    harness
        .get_all_by_label(tr("Location"))
        .last()
        .expect("the field")
        .focus();
    settle(&mut harness);
    press(&mut harness, ui::Modifiers::COMMAND, ui::Key::A);
    type_text(&mut harness, "Room 5");
    click(&mut harness, tr("Save"));
    assert!(matches!(
        &sent.borrow()[..],
        [Job::Modify { component, one: false, .. }] if component.contains("LOCATION:Room 5")
    ));
    click(&mut harness, "10:00 Standup");
    click(&mut harness, tr("Delete"));
    assert!(matches!(
        sent.borrow().last(),
        Some(Job::Remove { uid, rid, .. }) if uid == "a" && rid.is_empty()
    ));
    assert!(!shows(&harness, "10:00 Standup"));
}

#[test]
fn a_new_event_is_made_from_the_card_and_from_the_line() {
    let (mut harness, sent) = window();
    press(&mut harness, ui::Modifiers::COMMAND, ui::Key::N);
    type_text(&mut harness, "Dentist");
    press(&mut harness, ui::Modifiers::NONE, ui::Key::Enter);
    assert!(matches!(
        &sent.borrow()[..],
        [Job::Create { calendar, component }]
            if calendar == "system-calendar" && component.contains("SUMMARY:Dentist")
    ));
    assert!(shows(&harness, "09:00 Dentist"), "it shows at once");

    press(
        &mut harness,
        ui::Modifiers::COMMAND | ui::Modifiers::SHIFT,
        ui::Key::N,
    );
    type_text(&mut harness, "Lunch at 14:00");
    press(&mut harness, ui::Modifiers::NONE, ui::Key::Enter);
    assert!(matches!(
        sent.borrow().last(),
        Some(Job::Create { component, .. }) if component.contains("SUMMARY:Lunch")
    ));
    // A month's day has no room for them all; the day itself does.
    assert!(shows(&harness, &format!("+3 {}", tr("more"))));
    click(&mut harness, &format!("+3 {}", tr("more")));
    assert!(harness.state().calendar.mode == Mode::Day);
    assert!(shows(&harness, "14:00 Lunch"));
}

#[test]
fn a_repeating_event_asks_which_ones() {
    let (mut harness, sent) = window();
    click_first(&mut harness, "18:00 Gym");
    click(&mut harness, tr("Delete"));
    assert!(shows(&harness, tr("This event repeats")));
    assert!(sent.borrow().is_empty());
    click(&mut harness, tr("Only this one"));
    assert!(matches!(
        &sent.borrow()[..],
        [Job::Remove { uid, rid, .. }] if uid == "b" && !rid.is_empty()
    ));
    click_first(&mut harness, "18:00 Gym");
    click(&mut harness, tr("Save"));
    click(&mut harness, tr("All events"));
    assert!(matches!(
        sent.borrow().last(),
        Some(Job::Modify { one: false, .. })
    ));
}

#[test]
fn what_is_only_read_is_told_and_not_edited() {
    let (mut harness, sent) = window();
    click(&mut harness, "Holiday");
    assert!(harness
        .query_by_label_contains(tr("This calendar can only be read."))
        .is_some());
    assert!(!shows(&harness, tr("Save")));
    assert!(sent.borrow().is_empty());
}

#[test]
fn calendars_are_hidden_made_changed_and_deleted() {
    let (mut harness, sent) = window();
    click_last(&mut harness, "Holidays");
    assert!(matches!(
        &sent.borrow()[..],
        [Job::SetShown { calendar, shown: false }] if calendar.uid == "holidays"
    ));
    assert!(!shows(&harness, "Holiday"), "its events are hidden");

    command(&mut harness, Command::NewCalendar);
    type_text(&mut harness, "Work");
    press(&mut harness, ui::Modifiers::NONE, ui::Key::Enter);
    assert!(matches!(
        sent.borrow().last(),
        Some(Job::NewCalendar { name, .. }) if name == "Work"
    ));

    click(&mut harness, &format!("{}: Personal", tr("Edit calendar")));
    click(&mut harness, tr("Delete calendar"));
    click(&mut harness, tr("Delete"));
    assert!(matches!(
        sent.borrow().last(),
        Some(Job::DeleteCalendar(calendar)) if calendar.uid == "system-calendar"
    ));
}

#[test]
fn the_views_and_the_search() {
    let (mut harness, _) = window();
    assert!(harness.state().calendar.mode == Mode::Month);
    press(&mut harness, ui::Modifiers::COMMAND, ui::Key::Num2);
    let calendar = &harness.state().calendar;
    assert!(calendar.mode == Mode::Week);
    assert_eq!(calendar.range().0.weekday(), calendar.first_weekday);
    assert!(shows(&harness, "10:00 · Room 2 Standup"));
    press(&mut harness, ui::Modifiers::ALT, ui::Key::ArrowRight);
    assert!(harness.state().calendar.date == today().plus_days(7));
    press(&mut harness, ui::Modifiers::COMMAND, ui::Key::T);
    click(&mut harness, tr("Day"));
    assert!(harness.state().calendar.mode == Mode::Day);

    press(&mut harness, ui::Modifiers::COMMAND, ui::Key::F);
    type_text(&mut harness, "stand");
    assert_eq!(harness.state().calendar.results().len(), 1);
    assert!(shows(&harness, "10:00 Standup"));
    type_text(&mut harness, "zz");
    assert!(shows(&harness, tr("No events found.")));
    press(&mut harness, ui::Modifiers::NONE, ui::Key::Escape);
    assert!(harness.state().calendar.results().is_empty());
}

#[test]
fn an_event_dragged_down_an_hour_is_moved() {
    let (mut harness, sent) = window();
    press(&mut harness, ui::Modifiers::COMMAND, ui::Key::Num1);
    let from = harness
        .get_by_label("10:00 · Room 2 Standup")
        .rect()
        .center();
    let to = from + ui::vec2(0.0, HOUR);
    harness.drag_at(from);
    harness.step();
    harness.hover_at(from + ui::vec2(0.0, HOUR / 2.0));
    harness.step();
    harness.hover_at(to);
    harness.step();
    harness.drop_at(to);
    settle(&mut harness);
    assert!(
        matches!(
            &sent.borrow()[..],
            [Job::Modify { component, one: false, .. }] if component.contains("T110000")
        ),
        "moved to eleven"
    );
    assert!(shows(&harness, "11:00 · Room 2 Standup"));
}

#[test]
fn an_event_dragged_to_tomorrow_in_the_month_is_moved() {
    let (mut harness, sent) = window();
    let tomorrow = today().plus_days(1);
    let chip = harness.get_by_label("10:00 Standup").rect().center();
    // The day is named in the small month too: the month's own comes last.
    let cell = harness
        .get_all_by_label(&long_date(tomorrow.month, tomorrow.day, tomorrow.weekday()))
        .last()
        .expect("tomorrow")
        .rect()
        .center();
    harness.drag_at(chip);
    harness.step();
    harness.hover_at(cell);
    harness.step();
    harness.drop_at(cell);
    settle(&mut harness);
    let day = stamp(tomorrow);
    assert!(matches!(
        &sent.borrow()[..],
        [Job::Modify { component, .. }] if component.contains(&day)
    ));
}

#[test]
fn a_file_is_offered_and_added() {
    let (mut harness, sent) = window();
    harness
        .state_mut()
        .calendar
        .handle(Event::Found(vec![item("z", "Fair", "")]));
    settle(&mut harness);
    assert!(shows(&harness, tr("Add its events to the calendar?")));
    click(&mut harness, tr("Add"));
    assert!(matches!(
        sent.borrow().last(),
        Some(Job::Import { calendar, components })
            if calendar == "system-calendar" && components.len() == 1
    ));
}

#[test]
fn trouble_is_said() {
    let (mut harness, _) = window_with(Snapshot::default());
    harness
        .state_mut()
        .calendar
        .handle(Event::ReadFailed("no bus".into()));
    settle(&mut harness);
    assert!(shows(
        &harness,
        &format!("{} no bus", tr("Can't read your calendars"))
    ));
    press(&mut harness, ui::Modifiers::COMMAND, ui::Key::N);
    assert!(shows(&harness, tr("Can't add an event")));
}

#[test]
fn what_is_shown_is_worked_out_once_and_again_only_when_something_changes() {
    let (mut harness, _) = window();
    let first = harness.state_mut().calendar.visible();
    assert!(!first.is_empty());
    harness.run_steps(3);
    let later = harness.state_mut().calendar.visible();
    assert!(Rc::ptr_eq(&first, &later), "drawing must not expand again");

    // A new event shows at once.
    harness.state_mut().calendar.add("Dentist");
    let added = harness.state_mut().calendar.visible();
    assert!(added.iter().any(|o| o.summary == "Dentist"));

    // So does hiding a calendar.
    click(&mut harness, "Personal");
    let hidden = harness.state_mut().calendar.visible();
    assert!(hidden.iter().all(|o| o.calendar != "system-calendar"));

    // And whatever the server says next.
    harness
        .state_mut()
        .calendar
        .handle(Event::Loaded(Box::default()));
    assert!(harness.state_mut().calendar.visible().is_empty());
}
