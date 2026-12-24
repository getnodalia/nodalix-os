//! The window driven as a person would, without a display or a task server.

use std::cell::RefCell;
use std::rc::Rc;

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use glib::TimeZone;
use nodalix_nui::{ui, Screen, Shell};
use nodalix_pim::eds::{Snapshot, Source};
use nodalix_pim::when;
use recordatorios_core::View;

use crate::app::{Command, Reminders, LINGER};
use crate::i18n::tr;
use crate::store::{Event, Job};

struct State {
    reminders: Reminders,
    shell: Option<Shell>,
}

type Sent = Rc<RefCell<Vec<Job>>>;

fn item(uid: &str, title: &str, rest: &str) -> String {
    format!("BEGIN:VTODO\nUID:{uid}\nSUMMARY:{title}\n{rest}END:VTODO\n")
}

/// Two lists: the computer's own, with one reminder for today, and Shopping.
fn sample() -> Snapshot {
    let today = when::today(&TimeZone::utc());
    let day = format!("{:04}{:02}{:02}", today.year, today.month, today.day);
    Snapshot {
        sources: vec![
            Source::sample("system-task-list", "Tasks", "#3584e4"),
            Source::sample("shop", "Shopping", "#2ec27e"),
        ],
        objects: vec![
            (
                "system-task-list".into(),
                vec![item("a", "Call Ana", &format!("DUE;VALUE=DATE:{day}\n"))],
            ),
            ("shop".into(), vec![item("b", "Bread", "")]),
        ],
        writable: ["system-task-list".to_string(), "shop".to_string()].into(),
        errors: Vec::new(),
    }
}

fn window_with(snapshot: Snapshot) -> (Harness<'static, State>, Sent) {
    let sent = Sent::default();
    let jobs = sent.clone();
    let mut reminders = Reminders::with(
        Box::new(move |job| jobs.borrow_mut().push(job)),
        TimeZone::utc(),
    );
    reminders.handle(Event::Loaded(Box::new(snapshot)));
    let state = State {
        reminders,
        shell: None,
    };
    let mut harness = Harness::builder().with_size([880.0, 640.0]).build_ui_state(
        |ui, state: &mut State| {
            let shell = state
                .shell
                .get_or_insert_with(|| Shell::detached(ui.ctx().clone()));
            state.reminders.ui(ui, shell);
        },
        state,
    );
    settle(&mut harness);
    (harness, sent)
}

fn window() -> (Harness<'static, State>, Sent) {
    window_with(sample())
}

fn settle(harness: &mut Harness<'static, State>) {
    for _ in 0..4 {
        harness.step();
    }
}

fn click(harness: &mut Harness<'static, State>, label: &str) {
    harness.get_by_label(label).click();
    settle(harness);
}

fn press(harness: &mut Harness<'static, State>, modifiers: ui::Modifiers, key: ui::Key) {
    harness.key_press_modifiers(modifiers, key);
    settle(harness);
}

fn type_text(harness: &mut Harness<'static, State>, text: &str) {
    harness.event(ui::Event::Text(text.into()));
    settle(harness);
}

fn shows(harness: &Harness<'static, State>, label: &str) -> bool {
    harness.query_all_by_label(label).next().is_some()
}

fn command(harness: &mut Harness<'static, State>, command: Command) {
    let ctx = harness.ctx.clone();
    harness.state_mut().reminders.run(&ctx, command);
    settle(harness);
}

fn titles(harness: &Harness<'static, State>) -> Vec<String> {
    let reminders = &harness.state().reminders;
    let time = harness.ctx.input(|i| i.time);
    reminders
        .shown(time)
        .iter()
        .map(|at| reminders.tasks[*at].title())
        .collect()
}

#[test]
fn what_is_written_at_the_foot_is_added_to_the_day() {
    let (mut harness, sent) = window();
    assert_eq!(titles(&harness), ["Call Ana"]);
    // The field has the keyboard from the start.
    type_text(&mut harness, "Water the plants at 18:00");
    press(&mut harness, ui::Modifiers::NONE, ui::Key::Enter);
    assert!(matches!(
        &sent.borrow()[..],
        [Job::Create { list, component }]
            if list == "system-task-list"
                && component.contains("Water the plants")
                && component.contains("DUE")
    ));
    assert_eq!(titles(&harness).len(), 2);
    // And the next one can be typed at once.
    type_text(&mut harness, "Post");
    press(&mut harness, ui::Modifiers::NONE, ui::Key::Enter);
    assert_eq!(sent.borrow().len(), 2);
}

#[test]
fn a_ticked_reminder_stays_a_moment_and_then_leaves() {
    let (mut harness, sent) = window();
    let label = format!("{}: Call Ana", tr("Completed"));
    harness.get_by_label(&label).click();
    harness.step();
    harness.step();
    assert!(matches!(
        &sent.borrow()[..],
        [Job::Modify { component, .. }] if component.contains("STATUS:COMPLETED")
    ));
    assert_eq!(titles(&harness), ["Call Ana"]);
    let step = harness.ctx.input(|i| i.predicted_dt).max(0.01);
    for _ in 0..(LINGER / f64::from(step)) as usize + 4 {
        harness.step();
    }
    assert!(titles(&harness).is_empty());
    assert!(shows(&harness, tr("Nothing here.")));
    // Among the completed ones it can be unticked.
    harness.state_mut().reminders.view = View::Completed;
    settle(&mut harness);
    click(&mut harness, &label);
    assert!(!harness.state().reminders.tasks[0].done());
}

#[test]
fn the_sheet_changes_moves_and_deletes_a_reminder() {
    let (mut harness, sent) = window();
    click(&mut harness, "Call Ana");
    assert!(shows(&harness, tr("Reminder")));
    harness
        .get_all_by_label(tr("Flag"))
        .last()
        .expect("the switch")
        .click();
    settle(&mut harness);
    click(&mut harness, tr("Save"));
    assert!(matches!(
        &sent.borrow()[..],
        [Job::Modify { component, .. }] if component.contains("PRIORITY:1")
    ));
    assert!(harness.state().reminders.tasks[0].flagged());

    click(&mut harness, "Call Ana");
    harness
        .get_all_by_label(tr("List"))
        .last()
        .expect("the choice of list")
        .click();
    settle(&mut harness);
    harness
        .get_all_by_label("Shopping")
        .last()
        .expect("the choice")
        .click();
    settle(&mut harness);
    click(&mut harness, tr("Save"));
    assert!(matches!(
        sent.borrow().last(),
        Some(Job::Move { from, to, uid, .. })
            if from == "system-task-list" && to == "shop" && uid == "a"
    ));

    click(&mut harness, "Call Ana");
    click(&mut harness, tr("Delete"));
    assert!(matches!(
        sent.borrow().last(),
        Some(Job::Remove { list, uid }) if list == "shop" && uid == "a"
    ));
    assert!(titles(&harness).is_empty());
}

#[test]
fn lists_are_made_and_deleted() {
    let (mut harness, sent) = window();
    press(
        &mut harness,
        ui::Modifiers::COMMAND | ui::Modifiers::SHIFT,
        ui::Key::N,
    );
    type_text(&mut harness, "Work");
    press(&mut harness, ui::Modifiers::NONE, ui::Key::Enter);
    assert!(matches!(
        sent.borrow().last(),
        Some(Job::NewList { name, color }) if name == "Work" && color.starts_with('#')
    ));

    // Enter still creates it after a colour has taken the keyboard from the name.
    command(&mut harness, Command::NewList);
    type_text(&mut harness, "Trips");
    click(&mut harness, "#33d17a");
    press(&mut harness, ui::Modifiers::NONE, ui::Key::Enter);
    assert!(matches!(
        sent.borrow().last(),
        Some(Job::NewList { name, color }) if name == "Trips" && color == "#33d17a"
    ));

    click(&mut harness, "Shopping");
    assert_eq!(titles(&harness), ["Bread"]);
    command(&mut harness, Command::DeleteList);
    assert!(shows(
        &harness,
        &format!("{} “Shopping”?", tr("Delete list"))
    ));
    click(&mut harness, tr("Delete"));
    assert!(matches!(
        sent.borrow().last(),
        Some(Job::DeleteList(list)) if list.uid == "shop"
    ));
    assert!(harness.state().reminders.view == View::All);
}

#[test]
fn trouble_is_said() {
    let (mut harness, _) = window_with(Snapshot::default());
    harness
        .state_mut()
        .reminders
        .handle(Event::ReadFailed("no bus".into()));
    settle(&mut harness);
    assert!(shows(
        &harness,
        &format!("{}\nno bus", tr("Can't read your reminders"))
    ));
    type_text(&mut harness, "Milk");
    press(&mut harness, ui::Modifiers::NONE, ui::Key::Enter);
    assert!(shows(&harness, tr("Can't add a reminder")));
}

#[test]
fn a_list_deleted_elsewhere_is_not_shown() {
    let (mut harness, _) = window();
    harness.state_mut().reminders.view = View::List("shop".into());
    let mut snapshot = sample();
    snapshot.sources.pop();
    snapshot.objects.pop();
    harness
        .state_mut()
        .reminders
        .handle(Event::Loaded(Box::new(snapshot)));
    assert!(harness.state().reminders.view == View::All);
}
