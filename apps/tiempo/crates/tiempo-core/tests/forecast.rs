use tiempo_core::{parse, parse_sun, sky, units, zones, Sky};

/// Shaped as MET's `complete` answer: two hourly steps, a six hourly one the next day and the
/// bare instant a forecast ends with.
const FORECAST: &str = r#"{"type":"Feature","geometry":{"type":"Point","coordinates":[-3.7,40.4,660]},
"properties":{"meta":{"updated_at":"2026-12-21T19:00:00Z","units":{"air_temperature":"celsius"}},
"timeseries":[
{"time":"2026-12-21T20:00:00Z","data":{
 "instant":{"details":{"air_temperature":8.2,"relative_humidity":70,"wind_speed":3.0,"wind_from_direction":250,"air_pressure_at_sea_level":1021,"ultraviolet_index_clear_sky":0}},
 "next_1_hours":{"summary":{"symbol_code":"clearsky_night"},"details":{"precipitation_amount":0.2,"probability_of_precipitation":10}},
 "next_6_hours":{"summary":{"symbol_code":"rain"},"details":{"air_temperature_max":9.0,"air_temperature_min":2.5,"precipitation_amount":5.0}}}},
{"time":"2026-12-21T21:00:00Z","data":{
 "instant":{"details":{"air_temperature":7.0,"wind_speed":5.5}},
 "next_1_hours":{"summary":{"symbol_code":"lightrain"},"details":{"precipitation_amount":0.3,"probability_of_precipitation":60}}}},
{"time":"2026-12-22T06:00:00Z","data":{
 "instant":{"details":{"air_temperature":3.0}},
 "next_6_hours":{"summary":{"symbol_code":"partlycloudy_day"},"details":{"air_temperature_max":12.0,"air_temperature_min":3.0,"precipitation_amount":1.0}},
 "next_12_hours":{"summary":{"symbol_code":"cloudy"},"details":{}}}},
{"time":"2026-12-23T00:00:00Z","data":{"instant":{"details":{"air_temperature":4.0}}}}
]}}"#;

/// 2026-12-21T20:30:00Z.
const NOW: i64 = 1_797_885_000;

#[test]
fn a_forecast_becomes_hours_and_days() {
    let forecast = parse(FORECAST.as_bytes()).unwrap();
    assert_eq!(forecast.moments.len(), 4);
    let now = forecast.now(NOW).unwrap();
    assert_eq!(now.temperature, 8.2);
    assert_eq!(now.symbol(), "clearsky_night");
    assert!(forecast.now(NOW + 30 * 86_400).is_none());

    let hours = forecast.hours(NOW, 24);
    assert_eq!(hours.len(), 3);
    assert_eq!(hours[0].rain, Some(0.2));
    assert_eq!(hours[2].symbol, "partlycloudy_day");
    assert_eq!(forecast.hours(NOW + 3600, 24).len(), 2);

    let days = forecast.days(&glib::TimeZone::utc(), NOW);
    assert_eq!(days.len(), 2, "the bare last instant is not a day");
    let today = &days[0];
    assert_eq!((today.day, today.weekday), (21, 0));
    assert_eq!((today.high, today.low), (9.0, 2.5));
    // The hour by hour amounts, not the six hours that overlap them.
    assert!((today.rain - 0.5).abs() < 1e-9);
    assert_eq!(today.chance, Some(60.0));
    assert_eq!(today.wind, Some(5.5));
    assert_eq!(days[1].symbol, "cloudy");
    assert_eq!(days[1].high, 12.0);
}

#[test]
fn days_are_those_of_the_place() {
    let forecast = parse(FORECAST.as_bytes()).unwrap();
    // In Tokyo, 20:00 UTC on the 21st is already the 22nd.
    let zone = glib::TimeZone::from_offset(9 * 3600);
    let days = forecast.days(&zone, NOW);
    assert_eq!(days[0].day, 22);
}

#[test]
fn a_broken_answer_is_an_error_not_a_forecast() {
    assert!(parse(b"<html>").is_err());
    assert!(parse(br#"{"properties":{"meta":{"updated_at":""},"timeseries":[]}}"#).is_err());
}

#[test]
fn the_sun_is_read_to_the_minute() {
    let sun = parse_sun(
        br#"{"properties":{"body":"Sun",
        "sunrise":{"time":"2026-12-18T09:16+01:00","azimuth":140.12},
        "sunset":{"time":"2026-12-18T15:10+01:00","azimuth":219.87}}}"#,
    )
    .unwrap();
    assert_eq!(sun.set.unwrap() - sun.rise.unwrap(), 5 * 3600 + 54 * 60);
    let polar = parse_sun(br#"{"properties":{"sunrise":{"time":null}}}"#).unwrap();
    assert_eq!((polar.rise, polar.set), (None, None));
}

#[test]
fn symbols_say_what_the_sky_is_like() {
    assert_eq!(sky("heavyrainshowersandthunder_night").sky, Sky::Thunder);
    assert_eq!(sky("lightsleetshowers_day").sky, Sky::Sleet);
    assert_eq!(sky("heavyrain").sky, Sky::HeavyRain);
    assert_eq!(sky("lightrainshowers_day").sky, Sky::LightRain);
    assert_eq!(sky("clearsky_night").icon(), "weather-clear-night-symbolic");
    assert_eq!(sky("").sky, Sky::Unknown);
}

#[test]
fn units_follow_the_reader() {
    use units::Units;
    assert_eq!(Units::of_locale("en_US.UTF-8"), Units::Imperial);
    assert_eq!(Units::of_locale("es_ES"), Units::Metric);
    assert_eq!(Units::of_locale("C"), Units::Metric);
    assert_eq!(Units::Metric.degrees(-0.2), "0°");
    assert_eq!(Units::Imperial.degrees(100.0), "212°");
    assert_eq!(Units::Metric.speed(10.0), "36 km/h");
    assert_eq!(units::compass(350.0), 0);
    assert_eq!(units::compass(92.0), 2);
}

#[test]
fn the_nearest_zone_of_the_country_is_chosen() {
    let table = "# comment\nES\t+4024-00341\tEurope/Madrid\tSpain\nES\t+2806-01524\tAtlantic/Canary\nPT\t+3843-00908\tEurope/Lisbon\nES,AD\t+4230+00131\tEurope/Andorra\n";
    let zone = |c, lat, lon| zones::zone_for(table, c, lat, lon);
    assert_eq!(
        zone("ES", 28.47, -16.25).as_deref(),
        Some("Atlantic/Canary")
    );
    assert_eq!(zone("ES", 37.39, -5.98).as_deref(), Some("Europe/Madrid"));
    assert_eq!(zone("PT", 41.15, -8.61).as_deref(), Some("Europe/Lisbon"));
    assert_eq!(zone("FR", 48.85, 2.35), None);
}

/// Hourly steps from 2026-12-21T20:00Z, one for each amount of water, or of snow when negative.
fn hourly(amounts: &[f64]) -> Vec<u8> {
    let steps: Vec<String> = amounts
        .iter()
        .enumerate()
        .map(|(n, mm)| {
            let (day, hour) = (21 + (20 + n) / 24, (20 + n) % 24);
            let symbol = if *mm < 0.0 { "snow" } else { "cloudy" };
            format!(
                r#"{{"time":"2026-12-{day:02}T{hour:02}:00:00Z","data":{{
                    "instant":{{"details":{{"air_temperature":5.0}}}},
                    "next_1_hours":{{"summary":{{"symbol_code":"{symbol}"}},
                        "details":{{"precipitation_amount":{}}}}}}}}}"#,
                mm.abs()
            )
        })
        .collect();
    format!(
        r#"{{"properties":{{"meta":{{"updated_at":"2026-12-21T19:00:00Z"}},"timeseries":[{}]}}}}"#,
        steps.join(",")
    )
    .into_bytes()
}

#[test]
fn what_it_feels_like_counts_the_wind_and_the_damp() {
    let forecast = parse(FORECAST.as_bytes()).unwrap();
    let mut moment = forecast.moments[0].clone();
    (moment.temperature, moment.humidity, moment.wind) = (30.0, Some(50.0), Some(2.0));
    assert!((moment.feels_like() - 31.6).abs() < 0.05);
    (moment.temperature, moment.humidity, moment.wind) = (0.0, Some(80.0), Some(5.0));
    assert!((moment.feels_like() + 5.9).abs() < 0.05);
    // Without both there is nothing to correct it with.
    moment.humidity = None;
    assert_eq!(moment.feels_like(), 0.0);
}

#[test]
fn rain_is_announced_before_it_starts_and_stops() {
    use tiempo_core::Precipitation as P;
    let at = |amounts: &[f64]| parse(&hourly(amounts)).unwrap().precipitation(NOW);
    let nine = NOW + 1800;
    assert_eq!(
        at(&[0.0, 0.4, 0.0]),
        Some(P::Starting {
            time: nine,
            snow: false
        })
    );
    assert_eq!(
        at(&[1.0, 0.0]),
        Some(P::Stopping {
            time: nine,
            snow: false
        })
    );
    assert_eq!(at(&[-0.5, -0.5]), Some(P::Lasting { snow: true }));
    assert_eq!(at(&[0.0, 0.0]), None);
    // A trace is not rain, and what comes after half a day is not news yet.
    assert_eq!(at(&[0.0, 0.05]), None);
    let mut far = [0.0; 14];
    far[13] = 2.0;
    assert_eq!(at(&far), None);
}

#[test]
fn a_day_has_its_own_hours() {
    let forecast = parse(FORECAST.as_bytes()).unwrap();
    let utc = glib::TimeZone::utc();
    let days = forecast.days(&utc, NOW);
    // Today from the hour in force on, without what has passed.
    assert_eq!(forecast.hours_of(&utc, &days[0], NOW).len(), 2);
    assert_eq!(forecast.hours_of(&utc, &days[0], NOW + 3600).len(), 1);
    let tomorrow = forecast.hours_of(&utc, &days[1], NOW);
    assert_eq!(tomorrow.len(), 1);
    assert_eq!(tomorrow[0].temperature, 3.0);
}
