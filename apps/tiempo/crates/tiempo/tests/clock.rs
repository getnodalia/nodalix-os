//! Exercise the actual launcher without a display or any external service.
use serde_json::{json, Value};
use std::fs;
use std::process::Command;

#[test]
fn the_clock_reads_preferences_and_cached_geolocation_without_a_window() {
    let dir = std::env::temp_dir().join(format!("nodalix-clock-test-{}", std::process::id()));
    let settings = dir.join("config/nodalix");
    let cache = dir.join("cache/nodalix/weather");
    fs::create_dir_all(&settings).unwrap();
    fs::create_dir_all(&cache).unwrap();
    let run = || {
        let output = Command::new(env!("CARGO_BIN_EXE_nodalix-weather"))
            .arg("--clock")
            .env("XDG_CONFIG_HOME", dir.join("config"))
            .env("XDG_CACHE_HOME", dir.join("cache"))
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    fs::write(settings.join("services.ini"), "[Services]\nweather=\n").unwrap();
    assert_eq!(run()["status"], "empty");
    fs::write(
        settings.join("weather.ini"),
        "[Settings]\nhere=40.41680\t-3.70380\tES\tMadrid\tSpain\nselected=here\nunits=imperial\n",
    )
    .unwrap();
    assert_eq!(run()["status"], "off");
    fs::write(
        settings.join("services.ini"),
        "[Services]\nweather=http://127.0.0.1:1/w\n",
    )
    .unwrap();
    assert_eq!(run()["status"], "unavailable");
    let address = "http://127.0.0.1:1/w?lat=40.4168&lon=-3.7038";
    let key = glib::compute_checksum_for_string(glib::ChecksumType::Sha256, address).unwrap();
    let time = glib::DateTime::from_unix_utc(glib::real_time() / 1_000_000 + 3600)
        .unwrap()
        .format("%Y-%m-%dT%H:%M:%SZ")
        .unwrap()
        .to_string();
    let body = json!({"properties":{"meta":{"updated_at":time}, "timeseries":[
        {"time":time,"data":{"instant":{"details":{"air_temperature":0.0}}}}
    ]}});
    fs::write(cache.join(key.as_str()), format!("0\n\n{body}")).unwrap();
    let data = run();
    assert_eq!(data["status"], "ok");
    assert_eq!(data["name"], "Madrid");
    assert_eq!(data["hours"][0]["temperature"], "32°");
    assert!(!data["note"].as_str().unwrap().is_empty());
    assert!(!data.to_string().contains("40.4168"));
    fs::remove_dir_all(dir).unwrap();
}
