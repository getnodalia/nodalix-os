//! A MET Norway forecast (`locationforecast/2.0/complete`) as the hours and days of the place it
//! is for, and the small things a forecast is shown with.

mod forecast;
mod sky;
mod sun;
pub mod units;
pub mod zones;

pub use forecast::{parse, Day, Forecast, Hour, Moment, Period, Precipitation};
pub use sky::{sky, Look, Sky};
pub use sun::{parse_sun, Sun};

/// Who the forecasts are from, shown with them as their licence asks.
pub const CREDIT: &str = "MET Norway (CC BY 4.0)";

/// Unix seconds of a time as the services write it: the sun's has no seconds, which GLib wants.
fn instant(text: &str) -> Option<i64> {
    let mut text = text.to_string();
    if let Some(clock) = text.find('T').map(|t| t + 1) {
        let zone = text[clock..]
            .find(['Z', '+', '-'])
            .map_or(text.len(), |z| clock + z);
        if zone - clock == "00:00".len() {
            text.insert_str(zone, ":00");
        }
    }
    glib::DateTime::from_iso8601(&text, None)
        .ok()
        .map(|d| d.to_unix())
}
