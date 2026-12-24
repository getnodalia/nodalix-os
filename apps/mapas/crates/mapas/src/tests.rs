//! The window driven as a person would, without a display or the services.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use mapas_core::route::{Mode, Route, Step, Turn};
use nodalix_base::Settings;
use nodalix_nui::{ui, Screen, Shell};
use nodalix_online::places::Place;

use crate::app::{Command, Maps, Panel};
use crate::i18n::tr;
use crate::net::{End, Event, Job, NoRoute, Trouble};

struct State {
    maps: Maps,
    shell: Option<Shell>,
}

type Window = Harness<'static, State>;
type Sent = Rc<RefCell<Vec<Job>>>;

fn settings_file() -> PathBuf {
    static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let count = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let file =
        std::env::temp_dir().join(format!("nodalix-maps-test-{}-{count}", std::process::id()));
    let _ = std::fs::remove_file(&file);
    file
}

fn window_at(file: PathBuf) -> (Window, Sent) {
    let sent = Sent::default();
    let jobs = sent.clone();
    let maps = Maps::with(
        Box::new(move |job| jobs.borrow_mut().push(job)),
        Settings::at(file),
        true,
    );
    let state = State { maps, shell: None };
    let mut harness = Harness::builder()
        .with_size([1000.0, 700.0])
        .build_ui_state(
            |ui, state: &mut State| {
                let shell = state
                    .shell
                    .get_or_insert_with(|| Shell::detached(ui.ctx().clone()));
                state.maps.ui(ui, shell);
            },
            state,
        );
    settle(&mut harness);
    (harness, sent)
}

fn window() -> (Window, Sent) {
    window_at(settings_file())
}

/// The map asks for tiles as long as it is shown, so the frames are counted by hand.
fn settle(harness: &mut Window) {
    for _ in 0..4 {
        harness.step();
    }
}

fn click(harness: &mut Window, label: &str) {
    harness
        .get_all_by_label(label)
        .next()
        .expect("no such control")
        .click();
    settle(harness);
}

fn send(harness: &mut Window, event: Event) {
    let ctx = harness.ctx.clone();
    harness.state_mut().maps.handle(&ctx, event);
    settle(harness);
}

/// What was asked, tiles aside.
fn asked(sent: &Sent) -> Vec<String> {
    sent.borrow()
        .iter()
        .filter(|job| !matches!(job, Job::Tile(_)))
        .map(|job| format!("{job:?}"))
        .collect()
}

fn place(name: &str, latitude: f64, longitude: f64) -> Place {
    Place {
        name: name.into(),
        detail: format!("near {name}"),
        latitude,
        longitude,
        country: "es".into(),
    }
}

fn sample() -> Route {
    Route {
        distance: 4200.0,
        duration: 600.0,
        line: vec![(40.42, -3.70), (40.43, -3.69), (40.45, -3.68)],
        steps: vec![Step {
            turn: Turn::Depart,
            street: "Calle Mayor".into(),
            distance: 4200.0,
            at: (40.42, -3.70),
        }],
    }
}

fn type_and_enter(harness: &mut Window, field: &str, text: &str) {
    harness.get_by_label(field).focus();
    settle(harness);
    harness.get_by_label(field).type_text(text);
    settle(harness);
    harness.key_press(ui::Key::Enter);
    settle(harness);
}

fn turn_of(sent: &Sent) -> u64 {
    sent.borrow()
        .iter()
        .rev()
        .find_map(|job| match job {
            Job::Route { turn, .. } => Some(*turn),
            _ => None,
        })
        .expect("no route was asked for")
}

#[test]
fn the_map_asks_for_the_tiles_it_shows() {
    let (mut harness, sent) = window();
    let tiles = |sent: &Sent| {
        sent.borrow()
            .iter()
            .filter(|job| matches!(job, Job::Tile(_)))
            .count()
    };
    assert_eq!(tiles(&sent), 8, "no more than a few at once");
    let Some(Job::Tile(first)) = sent.borrow().first().map(|job| match job {
        Job::Tile(tile) => Job::Tile(*tile),
        _ => Job::Locate,
    }) else {
        panic!("a tile comes first");
    };
    let image = ui::ColorImage::filled([256, 256], ui::Color32::GREEN);
    send(
        &mut harness,
        Event::Tile {
            tile: first,
            image: Some(image),
        },
    );
    assert_eq!(tiles(&sent), 9, "one answered, one more asked");
    harness.get_by_label("© OpenStreetMap contributors");
}

#[test]
fn a_search_shows_what_was_found_and_a_choice_is_remembered() {
    let file = settings_file();
    let (mut harness, sent) = window_at(file.clone());
    type_and_enter(&mut harness, tr("Search places"), "prado");
    assert_eq!(asked(&sent), [r#"Search { words: "prado", end: None }"#]);
    send(
        &mut harness,
        Event::Found {
            end: None,
            found: Ok(vec![
                place("Museo del Prado", 40.41, -3.69),
                place("Pradolongo", 40.37, -3.70),
            ]),
        },
    );
    click(&mut harness, "Pradolongo");
    harness.get_by_label("near Pradolongo");
    assert!(matches!(harness.state().maps.panel, Panel::Place(_)));
    assert_eq!(harness.state().maps.recent.len(), 1);

    // Saved, it is listed at home, even after opening the app again.
    click(&mut harness, tr("Save place"));
    click(&mut harness, tr("Back"));
    harness.get_by_label(tr("Saved places"));
    let (again, _) = window_at(file);
    again.get_by_label("Pradolongo");
}

#[test]
fn a_search_that_fails_says_so() {
    let (mut harness, _sent) = window();
    type_and_enter(&mut harness, tr("Search places"), "nowhere");
    send(
        &mut harness,
        Event::Found {
            end: None,
            found: Ok(Vec::new()),
        },
    );
    harness.get_by_label(tr("Nothing found."));
    send(
        &mut harness,
        Event::Found {
            end: None,
            found: Err(Trouble::Unreachable),
        },
    );
    harness.get_by_label(tr("The place search can't be reached."));
}

#[test]
fn directions_start_where_the_computer_is() {
    let (mut harness, sent) = window();
    harness
        .state_mut()
        .maps
        .choose(place("Atocha", 40.40, -3.69));
    settle(&mut harness);
    click(&mut harness, tr("Directions"));
    assert!(asked(&sent)
        .last()
        .is_some_and(|j| j.contains("from: None")));
    harness.get_by_label(tr("Finding where you are…"));

    let turn = turn_of(&sent);
    send(
        &mut harness,
        Event::Route {
            turn,
            me: Some((40.42, -3.70)),
            route: Ok(Box::new(sample())),
        },
    );
    harness.get_by_label("10 min");
    harness.get_by_label("Copy directions").click();
    harness.step();
    let copied = harness
        .output()
        .platform_output
        .commands
        .iter()
        .any(|c| matches!(c, ui::OutputCommand::CopyText(text) if text.contains("Atocha")));
    assert!(copied, "{:?}", harness.output().platform_output.commands);
}

#[test]
fn another_way_of_travelling_asks_again_and_old_answers_are_dropped() {
    let (mut harness, sent) = window();
    harness
        .state_mut()
        .maps
        .choose(place("Atocha", 40.40, -3.69));
    settle(&mut harness);
    click(&mut harness, tr("Directions"));
    let old = turn_of(&sent);
    click(&mut harness, tr("On foot"));
    assert_eq!(harness.state().maps.directions.mode, Mode::Foot);
    assert!(turn_of(&sent) > old);
    send(
        &mut harness,
        Event::Route {
            turn: old,
            me: None,
            route: Ok(Box::new(sample())),
        },
    );
    assert!(harness.state().maps.directions.route.is_none());
    let turn = turn_of(&sent);
    send(
        &mut harness,
        Event::Route {
            turn,
            me: None,
            route: Err(NoRoute::NoWay),
        },
    );
    harness.get_by_label(tr("There is no route between these places."));
}

#[test]
fn a_start_can_be_searched_for_and_swapped() {
    let (mut harness, sent) = window();
    harness
        .state_mut()
        .maps
        .choose(place("Atocha", 40.40, -3.69));
    settle(&mut harness);
    click(&mut harness, tr("Directions"));
    type_and_enter(&mut harness, tr("From"), "sol");
    assert!(asked(&sent)
        .last()
        .is_some_and(|j| j.contains("end: Some(From)")));
    send(
        &mut harness,
        Event::Found {
            end: Some(End::From),
            found: Ok(vec![place("Sol", 40.42, -3.70)]),
        },
    );
    harness.get_by_label(tr("Choose the start"));
    click(&mut harness, "Sol");
    let before = asked(&sent).len();
    click(&mut harness, tr("Swap"));
    assert_eq!(asked(&sent).len(), before + 1);
    let directions = &harness.state().maps.directions;
    assert_eq!(
        directions.from.as_ref().map(|p| p.name.as_str()),
        Some("Atocha")
    );
    assert_eq!(directions.to.as_ref().map(|p| p.name.as_str()), Some("Sol"));
}

#[test]
fn a_right_click_drops_a_pin_and_names_it() {
    let (mut harness, sent) = window();
    harness.get_by_label(tr("Map")).click_secondary();
    settle(&mut harness);
    assert!(asked(&sent).last().is_some_and(|j| j.starts_with("Name")));
    harness.get_by_label(tr("Dropped pin"));
    send(
        &mut harness,
        Event::Named {
            ticket: 1,
            place: Some(place("Calle de Alcalá", 0.0, 0.0)),
        },
    );
    let Panel::Place(shown) = &harness.state().maps.panel else {
        panic!("the pin is shown");
    };
    assert_eq!(shown.name, "Calle de Alcalá");
    assert!(shown.latitude != 0.0, "the pin stays where it was dropped");
}

#[test]
fn a_geo_link_goes_there() {
    let (mut harness, sent) = window();
    let state = harness.state_mut();
    let shell = state.shell.as_mut().expect("shown once");
    state.maps.open(&["geo:41.38,2.17?z=15".into()], shell);
    settle(&mut harness);
    let (latitude, longitude, zoom) = harness.state().maps.map.centre();
    assert!((latitude - 41.38).abs() < 1e-6 && (longitude - 2.17).abs() < 1e-6);
    assert!((zoom - 15.0).abs() < 1e-6);
    assert!(asked(&sent).last().is_some_and(|j| j.starts_with("Name")));
}

#[test]
fn words_on_the_command_line_are_searched() {
    let (mut harness, sent) = window();
    let state = harness.state_mut();
    let shell = state.shell.as_mut().expect("shown once");
    let here = std::env::current_dir().expect("a directory");
    let given = here.join("Gran Vía Madrid").to_string_lossy().into_owned();
    state.maps.open(&[given], shell);
    settle(&mut harness);
    assert_eq!(
        asked(&sent),
        [r#"Search { words: "Gran Vía Madrid", end: None }"#]
    );
}

#[test]
fn the_keys_zoom_and_go_back_and_the_view_is_kept() {
    let file = settings_file();
    let (mut harness, _sent) = window_at(file.clone());
    let zoom = |h: &Window| h.state().maps.map.centre().2;
    let before = zoom(&harness);
    harness.key_press_modifiers(ui::Modifiers::COMMAND, ui::Key::Plus);
    settle(&mut harness);
    assert!((zoom(&harness) - before - 1.0).abs() < 1e-6);

    harness
        .state_mut()
        .maps
        .choose(place("Atocha", 40.40, -3.69));
    settle(&mut harness);
    harness.key_press(ui::Key::Escape);
    settle(&mut harness);
    assert_eq!(harness.state().maps.panel, Panel::Home);

    let ctx = harness.ctx.clone();
    harness.state_mut().maps.run(&ctx, Command::ZoomOut);
    let state = harness.state_mut();
    let shell = state.shell.as_mut().expect("shown once");
    assert!(state.maps.close(shell));
    let (again, _) = window_at(file);
    assert!((again.state().maps.map.centre().2 - zoom(&harness)).abs() < 0.01);
}

fn wheel(harness: &mut Window, at: ui::Pos2) {
    harness.hover_at(at);
    settle(harness);
    harness.event(ui::Event::MouseWheel {
        unit: ui::MouseWheelUnit::Line,
        delta: ui::vec2(0.0, 2.0),
        modifiers: ui::Modifiers::NONE,
        phase: ui::TouchPhase::Move,
        source: ui::MouseWheelSource::Wheel,
    });
    for _ in 0..30 {
        harness.step();
    }
}

#[test]
fn the_map_is_dragged_and_wheeled_but_not_through_the_panel() {
    let (mut harness, _sent) = window();
    let before = harness.state().maps.map.centre();

    // Over the panel, neither moves it.
    wheel(&mut harness, ui::pos2(150.0, 400.0));
    harness.drag_at(ui::pos2(150.0, 400.0));
    harness.hover_at(ui::pos2(250.0, 450.0));
    harness.drop_at(ui::pos2(250.0, 450.0));
    settle(&mut harness);
    assert_eq!(harness.state().maps.map.centre(), before);

    harness.drag_at(ui::pos2(700.0, 400.0));
    settle(&mut harness);
    harness.hover_at(ui::pos2(600.0, 400.0));
    settle(&mut harness);
    harness.drop_at(ui::pos2(600.0, 400.0));
    for _ in 0..60 {
        harness.step();
    }
    let dragged = harness.state().maps.map.centre();
    assert!(dragged.1 > before.1, "dragged left, the view goes east");

    wheel(&mut harness, ui::pos2(700.0, 400.0));
    assert!(harness.state().maps.map.centre().2 > dragged.2);
}
