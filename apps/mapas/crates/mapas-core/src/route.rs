//! Routes, from the OSRM servers FOSSGIS runs for OpenStreetMap: one for each way of going.

use serde::Deserialize;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Car,
    Bike,
    Foot,
}

impl Mode {
    pub const ALL: [Self; 3] = [Self::Car, Self::Bike, Self::Foot];

    pub fn name(self) -> &'static str {
        match self {
            Self::Car => "car",
            Self::Bike => "bike",
            Self::Foot => "foot",
        }
    }

    pub fn from_name(name: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|m| m.name() == name)
            .unwrap_or_default()
    }
}

/// The request for a route between two `(latitude, longitude)` points. `driving` is part of the
/// protocol and stands for whatever that server routes.
pub fn address(base: &str, mode: Mode, from: (f64, f64), to: (f64, f64)) -> String {
    format!(
        "{base}/routed-{}/route/v1/driving/{:.5},{:.5};{:.5},{:.5}\
         ?overview=full&geometries=geojson&steps=true",
        mode.name(),
        from.1,
        from.0,
        to.1,
        to.0
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    Depart,
    Arrive,
    Straight,
    Left,
    Right,
    SlightLeft,
    SlightRight,
    SharpLeft,
    SharpRight,
    Back,
    /// Which way out, when the server says.
    Roundabout(Option<u8>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub turn: Turn,
    /// The street, or its number; often empty on paths.
    pub street: String,
    /// Metres until the next instruction.
    pub distance: f64,
    pub at: (f64, f64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    /// Metres.
    pub distance: f64,
    /// Seconds.
    pub duration: f64,
    /// `(latitude, longitude)` along the way.
    pub line: Vec<(f64, f64)>,
    pub steps: Vec<Step>,
}

#[derive(Deserialize)]
struct Answer {
    code: String,
    #[serde(default)]
    routes: Vec<Found>,
}

#[derive(Deserialize)]
struct Found {
    distance: f64,
    duration: f64,
    geometry: Geometry,
    legs: Vec<Leg>,
}

#[derive(Deserialize)]
struct Geometry {
    /// Longitude first, as GeoJSON writes them.
    coordinates: Vec<[f64; 2]>,
}

#[derive(Deserialize)]
struct Leg {
    steps: Vec<FoundStep>,
}

#[derive(Deserialize)]
struct FoundStep {
    distance: f64,
    #[serde(default)]
    name: String,
    #[serde(default, rename = "ref")]
    number: String,
    maneuver: Maneuver,
}

#[derive(Deserialize)]
struct Maneuver {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    modifier: String,
    location: [f64; 2],
    exit: Option<u8>,
}

impl Maneuver {
    fn turn(&self) -> Turn {
        match self.kind.as_str() {
            "depart" => Turn::Depart,
            "arrive" => Turn::Arrive,
            "roundabout" | "rotary" => Turn::Roundabout(self.exit),
            _ => match self.modifier.as_str() {
                "left" => Turn::Left,
                "right" => Turn::Right,
                "slight left" => Turn::SlightLeft,
                "slight right" => Turn::SlightRight,
                "sharp left" => Turn::SharpLeft,
                "sharp right" => Turn::SharpRight,
                "uturn" => Turn::Back,
                _ => Turn::Straight,
            },
        }
    }
}

/// `Ok(None)` when there is no way between the two points.
pub fn parse(body: &[u8]) -> Result<Option<Route>, String> {
    let answer: Answer = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    match answer.code.as_str() {
        "Ok" => {}
        "NoRoute" | "NoSegment" => return Ok(None),
        code => return Err(code.to_string()),
    }
    let Some(found) = answer.routes.into_iter().next() else {
        return Ok(None);
    };
    let steps = found
        .legs
        .into_iter()
        .flat_map(|leg| leg.steps)
        .map(|step| Step {
            turn: step.maneuver.turn(),
            street: if step.name.is_empty() {
                step.number
            } else {
                step.name
            },
            distance: step.distance,
            at: (step.maneuver.location[1], step.maneuver.location[0]),
        })
        .collect();
    Ok(Some(Route {
        distance: found.distance,
        duration: found.duration,
        line: found
            .geometry
            .coordinates
            .into_iter()
            .map(|[lon, lat]| (lat, lon))
            .collect(),
        steps,
    }))
}

/// The smallest box around a line: south, west, north, east.
pub fn bounds(line: &[(f64, f64)]) -> Option<(f64, f64, f64, f64)> {
    let first = *line.first()?;
    Some(line.iter().fold(
        (first.0, first.1, first.0, first.1),
        |(south, west, north, east), &(lat, lon)| {
            (south.min(lat), west.min(lon), north.max(lat), east.max(lon))
        },
    ))
}

/// The closest zoom at which a box still fits in a map of `width` × `height` pixels, with 256
/// pixel tiles.
pub fn fitting_zoom(
    (south, west, north, east): (f64, f64, f64, f64),
    width: f64,
    height: f64,
) -> f64 {
    // Where a latitude falls on a Mercator world of height 1.
    let y = |lat: f64| {
        let lat = lat.clamp(-85.0, 85.0).to_radians();
        (1.0 - (lat.tan() + 1.0 / lat.cos()).ln() / std::f64::consts::PI) / 2.0
    };
    let across = ((east - west) / 360.0).max(1e-9);
    let down = (y(south) - y(north)).max(1e-9);
    // A tenth on each side is left clear.
    let fit = |pixels: f64, part: f64| (pixels * 0.8 / 256.0 / part).log2();
    fit(width, across).min(fit(height, down)).clamp(2.0, 17.0)
}
