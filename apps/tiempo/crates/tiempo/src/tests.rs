//! The window driven as a person would, without a display or a network.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use nodalix_base::Settings;
use nodalix_nui::{ui, Screen, Shell};
use nodalix_online::places::Place;
use tiempo_core::units::Units;
use tiempo_core::{sky, Sky};

use crate::app::{Command, Weather};
use crate::i18n::tr;
use crate::net::{Event, Fetched, Job, Trouble};

/// Shaped as MET's answer: two hours tonight and the two days after.
const FORECAST: &str = r#"{"type":"Feature","properties":{"meta":{"updated_at":"2026-12-21T19:00:00Z"},
"timeseries":[
{"time":"2026-12-21T20:00:00Z","data":{
 "instant":{"details":{"air_temperature":8.2,"relative_humidity":70,"wind_speed":3.0,"wind_from_direction":250,"air_pressure_at_sea_level":1021}},
 "next_1_hours":{"summary":{"symbol_code":"clearsky_night"},"details":{"precipitation_amount":0.0}},
 "next_6_hours":{"summary":{"symbol_code":"rain"},"details":{"air_temperature_max":9.0,"air_temperature_min":2.5,"precipitation_amount":5.0}}}},
{"time":"2026-12-21T21:00:00Z","data":{
 "instant":{"details":{"air_temperature":7.0}},
 "next_1_hours":{"summary":{"symbol_code":"lightrain"},"details":{"precipitation_amount":0.3,"probability_of_precipitation":60}}}},
{"time":"2026-12-22T06:00:00Z","data":{
 "instant":{"details":{"air_temperature":3.0}},
 "next_6_hours":{"summary":{"symbol_code":"partlycloudy_day"},"details":{"air_temperature_max":12.0,"air_temperature_min":3.0}}}},
{"time":"2026-12-23T00:00:00Z","data":{"instant":{"details":{"air_temperature":4.0}}}}
]}}"#;

/// 2026-12-21T20:30:00Z.
const NOW: i64 = 1_797_885_000;

struct State {
    weather: Weather,
    shell: Option<Shell>,
}

type Sent = Rc<RefCell<Vec<Job>>>;

fn madrid() -> Place {
    Place {
        name: "Madrid".into(),
        detail: "Comunidad de Madrid, España".into(),
        latitude: 40.4168,
        longitude: -3.7038,
        country: "ES".into(),
    }
}

/// Choices of its own for each test.
fn settings() -> Settings {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let name = format!(
        "nodalix-weather-test-{}-{}.ini",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    );
    let path = std::env::temp_dir().join(name);
    let _ = std::fs::remove_file(&path);
    Settings::at(path)
}

fn window() -> (Harness<'static, State>, Sent) {
    let sent = Sent::default();
    let jobs = sent.clone();
    let mut weather = Weather::with(Box::new(move |job| jobs.borrow_mut().push(job)), settings());
    weather.frozen = Some(NOW);
    weather.units = Units::Metric;
    let state = State {
        weather,
        shell: None,
    };
    let mut harness = Harness::builder().with_size([880.0, 720.0]).build_ui_state(
        |ui, state: &mut State| {
            let shell = state
                .shell
                .get_or_insert_with(|| Shell::detached(ui.ctx().clone()));
            state.weather.ui(ui, shell);
        },
        state,
    );
    settle(&mut harness);
    (harness, sent)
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

fn shows(harness: &Harness<'static, State>, label: &str) -> bool {
    harness.query_all_by_label(label).next().is_some()
}

fn tell(harness: &mut Harness<'static, State>, event: Event) {
    harness.state_mut().weather.handle(event);
    settle(harness);
}

fn forecast(key: &str) -> Event {
    Event::Fetched {
        key: key.to_string(),
        fetched: Ok(Box::new(Fetched {
            forecast: tiempo_core::parse(FORECAST.as_bytes()).expect("a forecast"),
            sun: None,
            stale: false,
        })),
    }
}

fn run(harness: &mut Harness<'static, State>, command: Command) {
    let ctx = harness.ctx.clone();
    harness.state_mut().weather.run(&ctx, command);
    settle(harness);
}

fn add_madrid(harness: &mut Harness<'static, State>) -> String {
    harness.state_mut().weather.add(madrid());
    let key = madrid().line();
    tell(harness, forecast(&key));
    key
}

#[test]
fn a_town_is_looked_up_and_added() {
    let (mut harness, sent) = window();
    assert!(shows(&harness, tr("No places yet")));
    harness
        .get_all_by_label(tr("Add a place"))
        .last()
        .expect("the button")
        .click();
    settle(&mut harness);
    harness.event(ui::Event::Text("Madrid".into()));
    settle(&mut harness);
    harness.key_press(ui::Key::Enter);
    settle(&mut harness);
    assert!(matches!(
        sent.borrow().last(),
        Some(Job::Search(query)) if query == "Madrid"
    ));
    // An answer to something else that was written is not taken.
    tell(
        &mut harness,
        Event::Found {
            query: "Mad".into(),
            found: Ok(vec![madrid()]),
        },
    );
    let choice = "Madrid, Comunidad de Madrid, España";
    assert!(!shows(&harness, choice));
    tell(
        &mut harness,
        Event::Found {
            query: "Madrid".into(),
            found: Ok(vec![madrid()]),
        },
    );
    click(&mut harness, choice);
    assert!(matches!(
        sent.borrow().last(),
        Some(Job::Fetch { place, .. }) if place.name == "Madrid"
    ));
    assert_eq!(harness.state().weather.places.len(), 1);
    assert!(!shows(&harness, choice), "the card has closed");
}

#[test]
fn a_forecast_is_shown_and_a_day_opens() {
    let (mut harness, _) = window();
    add_madrid(&mut harness);
    assert!(shows(&harness, "Madrid, 8°"), "the sidebar");
    assert!(shows(&harness, &format!("{}, 8°", tr("Clear"))), "now");
    let today = format!("{}, ", tr("Today"));
    assert_eq!(harness.state().weather.open_day, None);
    harness.get_by_label_contains(&today).click();
    settle(&mut harness);
    assert_eq!(harness.state().weather.open_day, Some(21));
    harness.get_by_label_contains(&today).click();
    settle(&mut harness);
    assert_eq!(harness.state().weather.open_day, None);
}

#[test]
fn a_failure_keeps_what_was_on_screen() {
    let (mut harness, _) = window();
    harness.state_mut().weather.add(madrid());
    let key = madrid().line();
    tell(
        &mut harness,
        Event::Fetched {
            key: key.clone(),
            fetched: Err(Trouble::Unreachable),
        },
    );
    let unreachable = tr("Can't get the forecast. Check your connection.");
    assert!(shows(&harness, unreachable));
    tell(&mut harness, forecast(&key));
    tell(
        &mut harness,
        Event::Fetched {
            key,
            fetched: Err(Trouble::Unreachable),
        },
    );
    assert!(shows(&harness, "Madrid, 8°"));
    assert!(!shows(&harness, unreachable));
}

#[test]
fn places_are_removed_and_units_changed() {
    let (mut harness, _) = window();
    let key = add_madrid(&mut harness);
    run(&mut harness, Command::Imperial);
    assert!(shows(&harness, "Madrid, 47°"));
    run(&mut harness, Command::Remove);
    assert!(harness.state().weather.places.is_empty());
    assert!(!harness.state().weather.states.contains_key(&key));
    assert!(shows(&harness, tr("No places yet")));
    // A late answer about it is dropped.
    tell(&mut harness, forecast(&key));
    assert!(harness.state().weather.states.is_empty());
}

#[test]
fn an_unavailable_location_is_said() {
    let (mut harness, sent) = window();
    run(&mut harness, Command::Here);
    assert!(matches!(
        sent.borrow().last(),
        Some(Job::Locate { asked: true })
    ));
    assert!(shows(&harness, tr("Finding where you are…")));
    tell(
        &mut harness,
        Event::Located {
            asked: true,
            place: None,
        },
    );
    assert!(shows(
        &harness,
        tr("Your location is not available. Turn on location services in Settings, under Privacy."),
    ));
}

#[test]
fn every_sky_can_be_drawn() {
    let names = [
        "clearsky",
        "fair",
        "partlycloudy",
        "cloudy",
        "fog",
        "lightrain",
        "rain",
        "heavyrain",
        "sleet",
        "snow",
        "rainandthunder",
        "something",
    ];
    let mut harness = Harness::new_ui(move |ui| {
        let shell = Shell::detached(ui.ctx().clone());
        for name in names {
            for time in ["day", "night"] {
                let (rect, _) = ui.allocate_exact_size(ui::vec2(32.0, 12.0), ui::Sense::hover());
                let look = sky(&format!("{name}_{time}"));
                crate::picture::paint(ui.painter(), &shell.look, rect, look);
            }
        }
    });
    harness.step();
    assert_eq!(sky("rainandthunder_night").sky, Sky::Thunder);
}

#[test]
fn the_clock_shows_the_next_hours_in_the_selected_units_and_zone() {
    let mut forecast = tiempo_core::parse(FORECAST.as_bytes()).unwrap();
    let zone = glib::TimeZone::from_identifier(Some("+01:00")).unwrap();
    let rows = crate::panel::hours(&forecast, NOW, &zone, Units::Imperial);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["time"], "22:00");
    assert_eq!(rows[0]["temperature"], "45°");
    assert_eq!(rows[0]["icon"], "weather-showers-scattered-symbolic");
    assert!(crate::panel::hours(&forecast, NOW + 3 * 86400, &zone, Units::Metric).is_empty());
    let mut hour = forecast.moments.remove(0);
    hour.time = NOW;
    forecast.moments = (0..15)
        .map(|i| {
            let mut row = hour.clone();
            row.time += i * 1800;
            row
        })
        .collect();
    let rows = crate::panel::hours(&forecast, NOW, &zone, Units::Metric);
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0]["temperature"], "8°");
    assert_eq!(rows[4]["time"], "01:30");
}
