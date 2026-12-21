//! Where each online service is. A line in `~/.config/nodalix/services.ini`, or for the whole
//! computer in `/etc/nodalix/services.ini`, replaces the address; an empty one switches the
//! service off. This is how a service that moves or asks us to stop is dealt with without a new
//! version of the app.
//!
//! ```ini
//! [Services]
//! weather=https://api.met.no/weatherapi/locationforecast/2.0/complete
//! geocoder=
//! ```

use std::path::PathBuf;

const GROUP: &str = "Services";

pub const WEATHER: (&str, &str) = (
    "weather",
    "https://api.met.no/weatherapi/locationforecast/2.0/complete",
);
pub const SUN: (&str, &str) = ("sun", "https://api.met.no/weatherapi/sunrise/3.0/sun");
pub const GEOCODER: (&str, &str) = ("geocoder", "https://nominatim.openstreetmap.org");
pub const TILES: (&str, &str) = ("tiles", "https://tile.openstreetmap.org/{z}/{x}/{y}.png");
pub const ROUTER: (&str, &str) = ("router", "https://routing.openstreetmap.de");

/// The address of a service, or `None` if it has been switched off.
pub fn address(service: (&str, &str)) -> Option<String> {
    let files = [
        glib::user_config_dir().join("nodalix/services.ini"),
        PathBuf::from("/etc/nodalix/services.ini"),
    ];
    choose(service, files.iter().map(|path| load(path)))
}

fn load(path: &std::path::Path) -> glib::KeyFile {
    let file = glib::KeyFile::new();
    // No file means nothing is changed.
    let _ = file.load_from_file(path, glib::KeyFileFlags::NONE);
    file
}

/// The first file that mentions the service wins; otherwise the built-in address.
fn choose(service: (&str, &str), files: impl Iterator<Item = glib::KeyFile>) -> Option<String> {
    let (key, built_in) = service;
    let set = files
        .into_iter()
        .find_map(|file| file.string(GROUP, key).ok());
    let address = set.map_or_else(|| built_in.to_string(), |s| s.trim().to_string());
    (!address.is_empty()).then(|| address.trim_end_matches('/').to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(text: &str) -> glib::KeyFile {
        let file = glib::KeyFile::new();
        file.load_from_data(text, glib::KeyFileFlags::NONE).unwrap();
        file
    }

    #[test]
    fn a_service_can_be_moved_or_switched_off() {
        let built_in = ("weather", "https://example.org/w/");
        assert_eq!(
            choose(built_in, std::iter::empty()).as_deref(),
            Some("https://example.org/w")
        );
        let user = file("[Services]\nweather=http://localhost:1/w\n");
        let system = file("[Services]\nweather=\n");
        assert_eq!(
            choose(built_in, [user, system].into_iter()).as_deref(),
            Some("http://localhost:1/w")
        );
        let off = file("[Services]\nweather=\n");
        assert_eq!(choose(built_in, [off].into_iter()), None);
    }
}
