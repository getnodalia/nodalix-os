//! MET's symbol codes (`heavyrainshowersandthunder_night`) as what the app says and draws.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sky {
    Clear,
    Fair,
    PartlyCloudy,
    Cloudy,
    Fog,
    LightRain,
    Rain,
    HeavyRain,
    Sleet,
    Snow,
    Thunder,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub sky: Sky,
    pub night: bool,
}

pub fn sky(symbol: &str) -> Look {
    let (name, when) = symbol.split_once('_').unwrap_or((symbol, ""));
    let kind = if name.contains("thunder") {
        Sky::Thunder
    } else if name.contains("sleet") {
        Sky::Sleet
    } else if name.contains("snow") {
        Sky::Snow
    } else if name.contains("rain") {
        if name.starts_with("light") {
            Sky::LightRain
        } else if name.starts_with("heavy") {
            Sky::HeavyRain
        } else {
            Sky::Rain
        }
    } else {
        match name {
            "clearsky" => Sky::Clear,
            "fair" => Sky::Fair,
            "partlycloudy" => Sky::PartlyCloudy,
            "cloudy" => Sky::Cloudy,
            "fog" => Sky::Fog,
            _ => Sky::Unknown,
        }
    };
    Look {
        sky: kind,
        night: when == "night",
    }
}

impl Look {
    /// The icon theme's symbolic picture of it.
    pub fn icon(self) -> &'static str {
        match (self.sky, self.night) {
            (Sky::Clear, false) => "weather-clear-symbolic",
            (Sky::Clear, true) => "weather-clear-night-symbolic",
            (Sky::Fair | Sky::PartlyCloudy, false) => "weather-few-clouds-symbolic",
            (Sky::Fair | Sky::PartlyCloudy, true) => "weather-few-clouds-night-symbolic",
            (Sky::Cloudy | Sky::Unknown, _) => "weather-overcast-symbolic",
            (Sky::Fog, _) => "weather-fog-symbolic",
            (Sky::LightRain, _) => "weather-showers-scattered-symbolic",
            (Sky::Rain | Sky::HeavyRain, _) => "weather-showers-symbolic",
            (Sky::Sleet | Sky::Snow, _) => "weather-snow-symbolic",
            (Sky::Thunder, _) => "weather-storm-symbolic",
        }
    }
}
