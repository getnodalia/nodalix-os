//! Looking a place up by name, and naming a point, with Nominatim (OpenStreetMap). Its rules:
//! one request a second, no search as you type, and the data is credited where it is shown.

use std::time::Duration;

use serde::Deserialize;

use crate::{encode, services, Client, Error, Rules};

pub const CREDIT: &str = "© OpenStreetMap contributors";

const RULES: Rules = Rules {
    fresh: Duration::from_secs(7 * 24 * 3600),
    gap: Duration::from_millis(1100),
};

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    /// Where it is, to tell two places of the same name apart.
    pub detail: String,
    pub latitude: f64,
    pub longitude: f64,
    /// Two letters, upper case; empty if unknown.
    pub country: String,
}

impl Place {
    /// One line that [`Place::from_line`] reads back, to be remembered.
    pub fn line(&self) -> String {
        let clean = |s: &str| s.replace(['\t', '\n'], " ");
        format!(
            "{:.5}\t{:.5}\t{}\t{}\t{}",
            self.latitude,
            self.longitude,
            self.country,
            clean(&self.name),
            clean(&self.detail)
        )
    }

    pub fn from_line(line: &str) -> Option<Self> {
        let mut parts = line.split('\t');
        let latitude = parts.next()?.parse().ok()?;
        let longitude = parts.next()?.parse().ok()?;
        let country = parts.next()?.to_string();
        let name = parts.next()?.to_string();
        let detail = parts.next().unwrap_or_default().to_string();
        on_earth(latitude, longitude).then_some(Self {
            name,
            detail,
            latitude,
            longitude,
            country,
        })
    }

    pub fn same_spot(&self, other: &Self) -> bool {
        (self.latitude - other.latitude).abs() < 0.001
            && (self.longitude - other.longitude).abs() < 0.001
    }
}

pub fn on_earth(latitude: f64, longitude: f64) -> bool {
    (-90.0..=90.0).contains(&latitude) && (-180.0..=180.0).contains(&longitude)
}

#[derive(Deserialize)]
struct Found {
    lat: String,
    lon: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    display_name: String,
    #[serde(default)]
    address: Address,
}

#[derive(Default, Deserialize)]
struct Address {
    #[serde(default)]
    city: String,
    #[serde(default)]
    town: String,
    #[serde(default)]
    village: String,
    #[serde(default)]
    country_code: String,
}

impl Found {
    fn place(self) -> Option<Place> {
        let latitude = self.lat.parse().ok()?;
        let longitude = self.lon.parse().ok()?;
        if !on_earth(latitude, longitude) {
            return None;
        }
        let mut parts = self.display_name.split(", ");
        let first = parts.next().unwrap_or_default().to_string();
        let name = [self.name, first]
            .into_iter()
            .find(|n| !n.is_empty())
            .or_else(|| {
                [self.address.city, self.address.town, self.address.village]
                    .into_iter()
                    .find(|n| !n.is_empty())
            })?;
        let mut detail: Vec<&str> = Vec::new();
        for part in parts {
            if part != name && !detail.contains(&part) {
                detail.push(part);
            }
        }
        Some(Place {
            name,
            detail: detail.join(", "),
            latitude,
            longitude,
            country: self.address.country_code.to_uppercase(),
        })
    }
}

/// The places in an answer to a search.
pub fn parse_search(body: &[u8]) -> Result<Vec<Place>, String> {
    let found: Vec<Found> = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    Ok(found.into_iter().filter_map(Found::place).collect())
}

/// The place in an answer about a point; `None` in the middle of the sea.
pub fn parse_reverse(body: &[u8]) -> Result<Option<Place>, String> {
    let value: serde_json::Value = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    if value.get("error").is_some() {
        return Ok(None);
    }
    let found: Found = serde_json::from_value(value).map_err(|e| e.to_string())?;
    Ok(found.place())
}

pub fn search_address(base: &str, query: &str, language: &str) -> String {
    format!(
        "{base}/search?q={}&format=jsonv2&addressdetails=1&limit=8&accept-language={}",
        encode(query.trim()),
        encode(language)
    )
}

/// `zoom` is how fine the name should be: 10 for a town, 18 for a building.
pub fn reverse_address(
    base: &str,
    latitude: f64,
    longitude: f64,
    zoom: u8,
    language: &str,
) -> String {
    format!(
        "{base}/reverse?lat={latitude:.4}&lon={longitude:.4}&zoom={zoom}&format=jsonv2\
         &addressdetails=1&accept-language={}",
        encode(language)
    )
}

/// Why a search gave nothing back.
#[derive(Debug)]
pub enum Problem {
    /// Switched off in `services.ini`.
    Off,
    Request(Error),
    Unreadable(String),
}

pub async fn search(client: &Client, query: &str, language: &str) -> Result<Vec<Place>, Problem> {
    let base = services::address(services::GEOCODER).ok_or(Problem::Off)?;
    let reply = client
        .get(&search_address(&base, query, language), RULES)
        .await
        .map_err(Problem::Request)?;
    parse_search(&reply.body).map_err(Problem::Unreadable)
}

pub async fn reverse(
    client: &Client,
    latitude: f64,
    longitude: f64,
    zoom: u8,
    language: &str,
) -> Result<Option<Place>, Problem> {
    let base = services::address(services::GEOCODER).ok_or(Problem::Off)?;
    let address = reverse_address(&base, latitude, longitude, zoom, language);
    let reply = client
        .get(&address, RULES)
        .await
        .map_err(Problem::Request)?;
    parse_reverse(&reply.body).map_err(Problem::Unreadable)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MADRID: &str = r#"[{"place_id":1,"lat":"40.4167047","lon":"-3.7035825",
        "category":"boundary","type":"administrative","name":"Madrid",
        "display_name":"Madrid, Comunidad de Madrid, España",
        "address":{"city":"Madrid","state":"Comunidad de Madrid","country":"España","country_code":"es"}},
        {"lat":"nowhere","lon":"0","display_name":"Broken"}]"#;

    #[test]
    fn a_search_answer_is_read() {
        let found = parse_search(MADRID.as_bytes()).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "Madrid");
        assert_eq!(found[0].detail, "Comunidad de Madrid, España");
        assert_eq!(found[0].country, "ES");
        assert!(parse_search(b"<html>").is_err());
        assert_eq!(
            parse_reverse(br#"{"error":"Unable to geocode"}"#).unwrap(),
            None
        );
    }

    #[test]
    fn a_place_is_remembered_in_one_line() {
        let place = parse_search(MADRID.as_bytes()).unwrap().remove(0);
        let back = Place::from_line(&place.line()).unwrap();
        assert!(back.same_spot(&place));
        assert_eq!(back.name, "Madrid");
        assert_eq!(back.detail, place.detail);
        assert_eq!(Place::from_line("91\t0\tES\tNorth of north"), None);
        assert_eq!(Place::from_line("nonsense"), None);
    }

    #[test]
    fn what_is_searched_cannot_change_the_request() {
        let address = search_address("https://n.example", "a&limit=100 #x", "es");
        assert!(address.contains("q=a%26limit%3D100%20%23x&format"));
    }
}
