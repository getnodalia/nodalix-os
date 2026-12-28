//! A single snapshot for the clock, with no window, service or location request.
//! Read the same selection, units and zone as the window. Only the short
//! presentation crosses the process boundary, never the saved place records.
use nodalix_base::Settings;
use nodalix_online::Client;
use serde_json::{json, Value};
use tiempo_core::{sky, units::Units, Forecast};

use crate::app::{Weather, HERE};
use crate::i18n::tr;
use crate::net::{forecast, Trouble};
use crate::page::clock;
use crate::picture::sky_name;

pub async fn read() -> Value {
    // Unlike Weather::new, with() does not start any workers or GeoClue.
    let mut weather = Weather::with(Box::new(|_| {}), Settings::open("weather"));
    let Some(place) = weather.current() else {
        return json!({"status":"empty"});
    };
    let key = weather.selected.clone();
    let here = key == HERE;
    let client = (!here).then(|| Client::new("Weather"));
    let (data, stale) = match forecast(client.as_ref(), &place).await {
        Ok(value) => value,
        Err(Trouble::Off) => return json!({"status":"off"}),
        Err(Trouble::Unreachable) => return json!({"status":"unavailable"}),
    };
    let zone = weather.zone(&key, &place);
    let now = glib::real_time() / 1_000_000;
    let hours = hours(&data, now, &zone, weather.units);
    if hours.is_empty() {
        return json!({"status":"unavailable"});
    }
    let note = if stale {
        tr("Saved forecast")
    } else if here {
        tr("Last known location")
    } else {
        ""
    };
    json!({
        "status": "ok",
        "name": place.name.chars().filter(|c| !c.is_control()).take(48).collect::<String>(),
        "note": note, "credit": tiempo_core::CREDIT, "hours": hours,
    })
}

pub(crate) fn hours(data: &Forecast, now: i64, zone: &glib::TimeZone, units: Units) -> Vec<Value> {
    let mut next = now;
    let mut rows = Vec::new();
    for moment in &data.moments {
        if moment.time < next || moment.time >= now + 24 * 3600 {
            continue;
        }
        let look = sky(moment.symbol());
        rows.push(json!({
            "time": clock(moment.time, zone),
            "icon": look.icon(),
            "description": sky_name(look.sky),
            "temperature": units.degrees(moment.temperature),
        }));
        if rows.len() == 5 {
            break;
        }
        next = moment.time + 3600;
    }
    rows
}
