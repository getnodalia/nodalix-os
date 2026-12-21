//! `geo:` links (RFC 5870), with the `?q=` that Android and others add to search.

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Point {
        latitude: f64,
        longitude: f64,
        zoom: Option<f64>,
    },
    Search(String),
}

fn point(text: &str) -> Option<(f64, f64)> {
    let mut parts = text.split(',');
    let latitude: f64 = parts.next()?.trim().parse().ok()?;
    let longitude: f64 = parts.next()?.trim().parse().ok()?;
    ((-90.0..=90.0).contains(&latitude) && (-180.0..=180.0).contains(&longitude))
        .then_some((latitude, longitude))
}

/// `%41` as the byte it stands for; `+` as a space, as queries write it.
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = (bytes[at] == b'%')
            .then(|| text.get(at + 1..at + 3))
            .flatten()
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(if bytes[at] == b'+' { b' ' } else { bytes[at] });
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// What a command line argument asks to see: a `geo:` link, or else words to search for.
pub fn read(argument: &str) -> Option<Target> {
    let argument = argument.trim();
    let Some(rest) = argument
        .get(..4)
        .filter(|s| s.eq_ignore_ascii_case("geo:"))
        .map(|_| &argument[4..])
    else {
        return (!argument.is_empty()).then(|| Target::Search(argument.to_string()));
    };
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let parameter = |name: &str| {
        query
            .split('&')
            .filter_map(|p| p.split_once('='))
            .find(|(k, _)| *k == name)
            .map(|(_, v)| v)
    };
    let at = point(path.split(';').next().unwrap_or_default());
    if let Some(words) = parameter("q") {
        // `geo:0,0?q=…` carries only words; a real point wins over its label.
        match at {
            Some((latitude, longitude)) if (latitude, longitude) != (0.0, 0.0) => {}
            _ => {
                let words = decode(words);
                return (!words.is_empty()).then_some(Target::Search(words));
            }
        }
    }
    let (latitude, longitude) = at?;
    Some(Target::Point {
        latitude,
        longitude,
        zoom: parameter("z").and_then(|z| z.parse().ok()),
    })
}

/// A link to a point that any browser opens.
pub fn web(latitude: f64, longitude: f64) -> String {
    format!(
        "https://www.openstreetmap.org/?mlat={latitude:.5}&mlon={longitude:.5}\
         #map=17/{latitude:.5}/{longitude:.5}"
    )
}
