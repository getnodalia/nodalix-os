use serde::Deserialize;

use crate::instant;

const HOUR: i64 = 3600;

#[derive(Deserialize)]
struct Feature {
    properties: Properties,
}

#[derive(Deserialize)]
struct Properties {
    meta: Meta,
    timeseries: Vec<Step>,
}

#[derive(Deserialize)]
struct Meta {
    updated_at: String,
}

#[derive(Deserialize)]
struct Step {
    time: String,
    data: Data,
}

#[derive(Deserialize)]
struct Data {
    instant: Instant,
    next_1_hours: Option<Next>,
    next_6_hours: Option<Next>,
    next_12_hours: Option<Next>,
}

#[derive(Deserialize)]
struct Instant {
    details: Details,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Details {
    air_temperature: Option<f64>,
    relative_humidity: Option<f64>,
    wind_speed: Option<f64>,
    wind_speed_of_gust: Option<f64>,
    wind_from_direction: Option<f64>,
    air_pressure_at_sea_level: Option<f64>,
    ultraviolet_index_clear_sky: Option<f64>,
    dew_point_temperature: Option<f64>,
}

#[derive(Deserialize)]
struct Next {
    summary: Option<Summary>,
    #[serde(default)]
    details: Amounts,
}

#[derive(Deserialize)]
struct Summary {
    symbol_code: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Amounts {
    precipitation_amount: Option<f64>,
    probability_of_precipitation: Option<f64>,
    air_temperature_max: Option<f64>,
    air_temperature_min: Option<f64>,
}

/// What is forecast for the hours that follow a moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Period {
    /// MET's name for the sky: `partlycloudy_day`.
    pub symbol: String,
    /// Millimetres.
    pub rain: Option<f64>,
    /// Per cent.
    pub chance: Option<f64>,
    pub high: Option<f64>,
    pub low: Option<f64>,
}

impl Period {
    fn read(next: Option<Next>) -> Option<Self> {
        let next = next?;
        Some(Self {
            symbol: next.summary.map(|s| s.symbol_code).unwrap_or_default(),
            rain: next.details.precipitation_amount,
            chance: next.details.probability_of_precipitation,
            high: next.details.air_temperature_max,
            low: next.details.air_temperature_min,
        })
    }
}

/// One step of the forecast. Temperatures in °C, wind in m/s, pressure in hPa.
#[derive(Clone, Debug, PartialEq)]
pub struct Moment {
    pub time: i64,
    pub temperature: f64,
    pub humidity: Option<f64>,
    pub wind: Option<f64>,
    pub gust: Option<f64>,
    /// Degrees from north, where the wind comes from.
    pub wind_from: Option<f64>,
    pub pressure: Option<f64>,
    pub uv: Option<f64>,
    pub dew_point: Option<f64>,
    pub next_hour: Option<Period>,
    pub next_six: Option<Period>,
    pub next_twelve: Option<Period>,
}

impl Moment {
    /// The sky right after this moment, from the shortest period known.
    pub fn symbol(&self) -> &str {
        [&self.next_hour, &self.next_six, &self.next_twelve]
            .into_iter()
            .flatten()
            .map(|p| p.symbol.as_str())
            .find(|s| !s.is_empty())
            .unwrap_or_default()
    }

    /// The temperature as the skin takes it, from the damp and the wind (Steadman's apparent
    /// temperature, as Australia's weather bureau writes it). The air's own without both.
    pub fn feels_like(&self) -> f64 {
        let (Some(humidity), Some(wind)) = (self.humidity, self.wind) else {
            return self.temperature;
        };
        let vapour = humidity / 100.0
            * 6.105
            * (17.27 * self.temperature / (237.7 + self.temperature)).exp();
        self.temperature + 0.33 * vapour - 0.70 * wind - 4.0
    }

    fn as_hour(&self) -> Hour {
        Hour {
            time: self.time,
            temperature: self.temperature,
            symbol: self.symbol().to_string(),
            rain: self.short().and_then(|p| p.rain),
            chance: self.short().and_then(|p| p.chance),
        }
    }

    fn short(&self) -> Option<&Period> {
        self.next_hour.as_ref().or(self.next_six.as_ref())
    }

    /// How many hours [`Moment::short`] covers.
    fn covers(&self) -> i64 {
        if self.next_hour.is_some() {
            HOUR
        } else {
            6 * HOUR
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hour {
    pub time: i64,
    pub temperature: f64,
    pub symbol: String,
    pub rain: Option<f64>,
    pub chance: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Day {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    /// Monday is 0.
    pub weekday: u32,
    pub high: f64,
    pub low: f64,
    pub rain: f64,
    pub chance: Option<f64>,
    pub wind: Option<f64>,
    pub symbol: String,
}

/// What is about to change in the sky, for the next half day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Precipitation {
    Starting { time: i64, snow: bool },
    Stopping { time: i64, snow: bool },
    Lasting { snow: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Forecast {
    /// When MET last computed it.
    pub updated: i64,
    pub moments: Vec<Moment>,
}

pub fn parse(body: &[u8]) -> Result<Forecast, String> {
    let feature: Feature = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    let properties = feature.properties;
    let mut moments: Vec<Moment> = properties
        .timeseries
        .into_iter()
        .filter_map(|step| {
            let d = step.data.instant.details;
            Some(Moment {
                time: instant(&step.time)?,
                temperature: d.air_temperature?,
                humidity: d.relative_humidity,
                wind: d.wind_speed,
                gust: d.wind_speed_of_gust,
                wind_from: d.wind_from_direction,
                pressure: d.air_pressure_at_sea_level,
                uv: d.ultraviolet_index_clear_sky,
                dew_point: d.dew_point_temperature,
                next_hour: Period::read(step.data.next_1_hours),
                next_six: Period::read(step.data.next_6_hours),
                next_twelve: Period::read(step.data.next_12_hours),
            })
        })
        .collect();
    moments.sort_by_key(|m| m.time);
    if moments.is_empty() {
        return Err("no forecast in the answer".into());
    }
    Ok(Forecast {
        updated: instant(&properties.meta.updated_at).unwrap_or(moments[0].time),
        moments,
    })
}

impl Forecast {
    /// The step in force at `at`; `None` once the whole forecast is in the past.
    pub fn now(&self, at: i64) -> Option<&Moment> {
        let past = self.moments.iter().rposition(|m| m.time <= at);
        let found = &self.moments[past.unwrap_or(0)];
        (at - found.time < 12 * HOUR).then_some(found)
    }

    /// The next `count` steps from the one in force at `at`: hourly for the first days.
    pub fn hours(&self, at: i64, count: usize) -> Vec<Hour> {
        self.ahead(at).take(count).map(Moment::as_hour).collect()
    }

    /// The steps not yet over at `at` that say what follows them.
    fn ahead(&self, at: i64) -> impl Iterator<Item = &Moment> {
        let from = self.moments.iter().rposition(|m| m.time <= at).unwrap_or(0);
        self.moments[from..]
            .iter()
            .filter(move |m| m.short().is_some() && at < m.time + m.covers())
    }

    /// The hours left of one of [`Forecast::days`]; six hourly ones further out.
    pub fn hours_of(&self, zone: &glib::TimeZone, day: &Day, at: i64) -> Vec<Hour> {
        let date = |time: i64| {
            let (year, month, day) = glib::DateTime::from_unix_utc(time)
                .and_then(|d| d.to_timezone(zone))
                .ok()?
                .ymd();
            Some((year, month.unsigned_abs(), day.unsigned_abs()))
        };
        let wanted = Some((day.year, day.month, day.day));
        self.ahead(at)
            .filter(|m| date(m.time) == wanted)
            .map(Moment::as_hour)
            .collect()
    }

    /// Whether rain or snow is about to start or stop, hour by hour, in the next twelve.
    pub fn precipitation(&self, at: i64) -> Option<Precipitation> {
        // Less than a tenth of a millimetre is a trace.
        let water = |m: &Moment| {
            let next = m.next_hour.as_ref()?;
            let snow = crate::sky(&next.symbol).sky == crate::Sky::Snow;
            Some((m.time, next.rain.unwrap_or(0.0) >= 0.1, snow))
        };
        let mut hours = self
            .ahead(at)
            .take_while(|m| m.time < at + 12 * HOUR)
            .map_while(water);
        let (_, wet, snow) = hours.next()?;
        if wet {
            Some(match hours.find(|(_, wet, _)| !wet) {
                Some((time, ..)) => Precipitation::Stopping { time, snow },
                None => Precipitation::Lasting { snow },
            })
        } else {
            hours
                .find(|(_, wet, _)| *wet)
                .map(|(time, _, snow)| Precipitation::Starting { time, snow })
        }
    }

    /// The days of the forecast as they fall in `zone`, from the one of `at` on.
    pub fn days(&self, zone: &glib::TimeZone, at: i64) -> Vec<Day> {
        let local = |time: i64| {
            glib::DateTime::from_unix_utc(time)
                .and_then(|d| d.to_timezone(zone))
                .ok()
        };
        let Some(today) = local(at) else {
            return Vec::new();
        };
        let today = today.ymd();
        let mut days: Vec<(Day, Vec<&Moment>)> = Vec::new();
        for moment in &self.moments {
            let Some(when) = local(moment.time) else {
                continue;
            };
            let (year, month, day) = when.ymd();
            if (year, month, day) < today {
                continue;
            }
            let (month, day) = (month.unsigned_abs(), day.unsigned_abs());
            match days.last_mut() {
                Some((d, all)) if (d.year, d.month, d.day) == (year, month, day) => {
                    all.push(moment);
                }
                _ => days.push((
                    Day {
                        year,
                        month,
                        day,
                        weekday: when.day_of_week().unsigned_abs() - 1,
                        high: f64::MIN,
                        low: f64::MAX,
                        rain: 0.0,
                        chance: None,
                        wind: None,
                        symbol: String::new(),
                    },
                    vec![moment],
                )),
            }
        }
        // Rain is added once for each hour, from whichever period first covers it.
        let mut counted_until = i64::MIN;
        for (day, moments) in &mut days {
            for moment in moments.iter() {
                let six = moment.next_six.as_ref();
                for t in [
                    Some(moment.temperature),
                    six.and_then(|p| p.high),
                    six.and_then(|p| p.low),
                ]
                .into_iter()
                .flatten()
                {
                    day.high = day.high.max(t);
                    day.low = day.low.min(t);
                }
                if let Some(wind) = moment.wind {
                    day.wind = Some(day.wind.map_or(wind, |w| w.max(wind)));
                }
                if let Some(period) = moment.short() {
                    if moment.time >= counted_until {
                        day.rain += period.rain.unwrap_or(0.0);
                        counted_until = moment.time + moment.covers();
                    }
                    if let Some(chance) = period.chance {
                        day.chance = Some(day.chance.map_or(chance, |c| c.max(chance)));
                    }
                }
            }
            let hour_of = |m: &&Moment| local(m.time).map_or(0, |d| d.hour());
            // The sky of the day: the twelve hours from the morning, else what is nearest noon.
            day.symbol = moments
                .iter()
                .filter(|m| (5..=10).contains(&hour_of(m)))
                .find_map(|m| m.next_twelve.as_ref())
                .map(|p| p.symbol.clone())
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    moments
                        .iter()
                        .filter(|m| !m.symbol().is_empty())
                        .min_by_key(|m| (hour_of(m) - 12).abs())
                        .map(|m| m.symbol().to_string())
                })
                .unwrap_or_default();
        }
        // The last step of a forecast is a bare instant: not enough to call a day.
        days.into_iter()
            .map(|(day, _)| day)
            .filter(|d| !d.symbol.is_empty())
            .collect()
    }
}
