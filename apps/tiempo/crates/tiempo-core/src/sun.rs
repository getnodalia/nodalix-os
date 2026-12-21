use serde::Deserialize;

use crate::instant;

#[derive(Deserialize)]
struct Feature {
    properties: Properties,
}

#[derive(Deserialize)]
struct Properties {
    #[serde(default)]
    sunrise: Option<Event>,
    #[serde(default)]
    sunset: Option<Event>,
}

#[derive(Deserialize)]
struct Event {
    time: Option<String>,
}

/// When the sun rises and sets; `None` where it does not that day, near the poles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sun {
    pub rise: Option<i64>,
    pub set: Option<i64>,
}

/// An answer of `sunrise/3.0/sun`.
pub fn parse_sun(body: &[u8]) -> Result<Sun, String> {
    let feature: Feature = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    let at = |event: Option<Event>| event.and_then(|e| e.time).and_then(|t| instant(&t));
    Ok(Sun {
        rise: at(feature.properties.sunrise),
        set: at(feature.properties.sunset),
    })
}
