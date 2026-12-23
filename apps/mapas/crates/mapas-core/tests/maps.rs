use mapas_core::link::{self, Target};
use mapas_core::recent::remember;
use mapas_core::route::{self, Mode, Turn};
use mapas_core::words;

/// Shaped as OSRM answers with `geometries=geojson&steps=true`.
const ROUTE: &str = r#"{"code":"Ok","routes":[{"distance":1520.4,"duration":312.0,
"geometry":{"type":"LineString","coordinates":[[-3.70,40.41],[-3.69,40.42],[-3.68,40.415]]},
"legs":[{"steps":[
 {"distance":900,"name":"Calle Mayor","maneuver":{"type":"depart","location":[-3.70,40.41]}},
 {"distance":400,"name":"","ref":"M-30","maneuver":{"type":"turn","modifier":"slight right","location":[-3.69,40.42]}},
 {"distance":220,"name":"Plaza","maneuver":{"type":"roundabout","modifier":"right","exit":2,"location":[-3.685,40.417]}},
 {"distance":0,"name":"Plaza","maneuver":{"type":"arrive","location":[-3.68,40.415]}}
]}]}],"waypoints":[]}"#;

#[test]
fn a_route_is_read_with_its_points_the_right_way_round() {
    let found = route::parse(ROUTE.as_bytes()).unwrap().unwrap();
    assert_eq!(found.line[0], (40.41, -3.70));
    assert_eq!(found.steps.len(), 4);
    assert_eq!(found.steps[1].street, "M-30");
    assert_eq!(found.steps[2].turn, Turn::Roundabout(Some(2)));
    let said: Vec<String> = found
        .steps
        .iter()
        .map(|s| words::instruction(s, true))
        .collect();
    assert_eq!(
        said,
        [
            "Sal por Calle Mayor",
            "Gira ligeramente a la derecha en M-30",
            "En la rotonda, toma la salida 2 hacia Plaza",
            "Has llegado"
        ]
    );
    assert_eq!(
        words::instruction(&found.steps[0], false),
        "Set off on Calle Mayor"
    );
}

#[test]
fn no_way_and_broken_answers_differ() {
    assert_eq!(
        route::parse(br#"{"code":"NoRoute","message":"x"}"#),
        Ok(None)
    );
    assert!(route::parse(br#"{"code":"InvalidQuery"}"#).is_err());
    assert!(route::parse(b"<html>").is_err());
}

#[test]
fn the_request_puts_longitude_first_and_picks_the_server_for_the_mode() {
    let address = route::address("https://r", Mode::Foot, (40.4, -3.7), (41.0, -4.0));
    assert!(address.starts_with(
        "https://r/routed-foot/route/v1/driving/-3.70000,40.40000;-4.00000,41.00000?"
    ));
    assert_eq!(Mode::from_name("bike"), Mode::Bike);
    assert_eq!(Mode::from_name("plane"), Mode::Car);
}

#[test]
fn a_route_is_framed() {
    let found = route::parse(ROUTE.as_bytes()).unwrap().unwrap();
    let bounds = route::bounds(&found.line).unwrap();
    assert_eq!(bounds, (40.41, -3.70, 40.42, -3.68));
    let near = route::fitting_zoom(bounds, 800.0, 600.0);
    let far = route::fitting_zoom((36.0, -9.0, 43.0, 3.0), 800.0, 600.0);
    assert!((13.0..17.0).contains(&near), "{near}");
    assert!((4.0..7.0).contains(&far), "{far}");
    assert_eq!(route::bounds(&[]), None);
}

#[test]
fn links_are_points_or_searches() {
    let madrid = Target::Point {
        latitude: 40.4,
        longitude: -3.7,
        zoom: None,
    };
    assert_eq!(link::read("geo:40.4,-3.7"), Some(madrid.clone()));
    assert_eq!(link::read("GEO:40.4,-3.7,650;u=30"), Some(madrid.clone()));
    assert_eq!(link::read("geo:40.4,-3.7?q=Sol"), Some(madrid));
    assert_eq!(
        link::read("geo:0,0?q=Calle+Mayor%201%2C+Madrid"),
        Some(Target::Search("Calle Mayor 1, Madrid".into()))
    );
    assert_eq!(
        link::read("geo:1,2?z=12"),
        Some(Target::Point {
            latitude: 1.0,
            longitude: 2.0,
            zoom: Some(12.0)
        })
    );
    assert_eq!(link::read("geo:95,0"), None);
    assert_eq!(link::read("geo:"), None);
    assert_eq!(link::read("Retiro"), Some(Target::Search("Retiro".into())));
    assert_eq!(link::read("añoé"), Some(Target::Search("añoé".into())));
}

#[test]
fn distances_and_times_are_short() {
    assert_eq!(words::distance(846.0, false, true), "850 m");
    assert_eq!(words::distance(3449.0, false, true), "3,4 km");
    assert_eq!(words::distance(120_400.0, false, false), "120 km");
    assert_eq!(words::distance(100.0, true, false), "330 ft");
    assert_eq!(words::distance(5000.0, true, false), "3.1 mi");
    assert_eq!(words::duration(29.0), "1 min");
    assert_eq!(words::duration(7500.0), "2 h 05 min");
}

#[test]
fn a_route_can_be_taken_away_as_text() {
    let found = route::parse(ROUTE.as_bytes()).unwrap().unwrap();
    assert_eq!(
        words::itinerary("Sol", "Retiro", &found, false, true),
        "De Sol a Retiro\n1,5 km · 5 min\n\n\
         1. Sal por Calle Mayor (900 m)\n\
         2. Gira ligeramente a la derecha en M-30 (400 m)\n\
         3. En la rotonda, toma la salida 2 hacia Plaza (220 m)\n\
         4. Has llegado"
    );
    assert!(words::itinerary("A", "B", &found, true, false)
        .starts_with("From A to B\n0.9 mi · 5 min\n\n1. Set off on Calle Mayor (0.6 mi)\n"));
}

#[test]
fn the_places_looked_at_lately_come_first_and_once() {
    let mut recent = vec!["b", "a"];
    remember(&mut recent, "c", |x, y| x == y, 3);
    assert_eq!(recent, ["c", "b", "a"]);
    remember(&mut recent, "a", |x, y| x == y, 3);
    assert_eq!(recent, ["a", "c", "b"]);
    remember(&mut recent, "d", |x, y| x == y, 3);
    assert_eq!(recent, ["d", "a", "c"]);
}
