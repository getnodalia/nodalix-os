//! The time zone of a place, from the system's table of zones: of those of its country, the one
//! whose city is nearest. Good to the zone's name, which is all a clock needs.

pub const TABLE: &str = "/usr/share/zoneinfo/zone1970.tab";

/// `+DDMM` or `+DDMMSS` (and three digits of degrees for longitude) as degrees.
fn angle(text: &str, degree_digits: usize) -> Option<f64> {
    let sign = match text.get(..1)? {
        "+" => 1.0,
        "-" => -1.0,
        _ => return None,
    };
    let digits = text.get(1..)?;
    let degrees: f64 = digits.get(..degree_digits)?.parse().ok()?;
    let minutes: f64 = digits.get(degree_digits..degree_digits + 2)?.parse().ok()?;
    Some(sign * (degrees + minutes / 60.0))
}

fn position(text: &str) -> Option<(f64, f64)> {
    let split = text.get(1..)?.find(['+', '-'])? + 1;
    Some((angle(text.get(..split)?, 2)?, angle(text.get(split..)?, 3)?))
}

/// `table` is the contents of [`TABLE`]; `country` two letters.
pub fn zone_for(table: &str, country: &str, latitude: f64, longitude: f64) -> Option<String> {
    let distance = |(lat, lon): (f64, f64)| {
        let east = (lon - longitude + 540.0).rem_euclid(360.0) - 180.0;
        (lat - latitude).powi(2) + (east * latitude.to_radians().cos()).powi(2)
    };
    table
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|line| {
            let mut fields = line.split('\t');
            let countries = fields.next()?;
            let at = position(fields.next()?)?;
            let name = fields.next()?;
            countries
                .split(',')
                .any(|c| c == country)
                .then(|| (distance(at), name))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, name)| name.to_string())
}
