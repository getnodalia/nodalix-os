//! The actual clock reader and both Calendar launches on a disposable bus and display.
#![cfg(target_os = "linux")]

use nodalix_pim::date::Date;
use nodalix_pim::eds::{Eds, Kind, Source};
use nodalix_pim::event::{self, Draft, Repeat};
use serde_json::{json, Value};
use std::os::unix::fs::DirBuilderExt;
use std::process::Command;
use std::time::Duration;

const READER: &str = env!("CARGO_BIN_EXE_nodalix-agenda");
const CALENDAR: &str = env!("CARGO_BIN_EXE_nodalix-calendar");

#[test]
fn clock_and_calendar() {
    // Never use the invoking user's bus, XDG directories or display.
    let marker = "NODALIX_CLOCK_DISPOSABLE_HOME";
    if let Some(home) = std::env::var_os(marker) {
        assert_eq!(std::env::var_os("HOME"), Some(home.clone()));
        assert_eq!(std::env::var_os("XDG_RUNTIME_DIR"), Some(home));
        exercise();
        return;
    }
    let dir = std::env::temp_dir().join(format!("clock-{}", glib::uuid_string_random()));
    std::fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let result = Command::new("xvfb-run")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("LANG", "C.UTF-8")
        .env("HOME", &dir)
        .env("XDG_RUNTIME_DIR", &dir)
        .env(marker, &dir)
        .env("TZ", "UTC")
        .env("GTK_A11Y", "none")
        .args(["-a", "dbus-run-session", "--", "timeout", "60"])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", "clock_and_calendar", "--nocapture"])
        .status();
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(result.expect("xvfb-run with dbus-run-session").success());
}

fn source(eds: &Eds, uid: &str, shown: bool) -> Source {
    for _ in 0..50 {
        if let Some(source) = eds
            .sources(Kind::Events)
            .unwrap()
            .into_iter()
            .find(|s| s.uid == uid && s.shown == shown)
        {
            return source;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("calendar visibility did not reach the server");
}

fn page() -> Value {
    let output = Command::new(READER).arg("20261228").output().unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let data: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(data[0], 1);
    assert_eq!(data[1], "20261228");
    assert!(!data.to_string().contains("NOT_FOR_CLOCK"));
    data[3].clone()
}

fn exercise() {
    let eds = Eds::connect().expect("Evolution Data Server");
    let uid = eds
        .create_source(Kind::Events, "NOT_FOR_CLOCK", "#abcdef")
        .unwrap();
    let calendar = source(&eds, &uid, true);
    for (day, private) in [(4, false), (5, true)] {
        let mut draft = Draft::new(Date::new(2027, 1, day).unwrap(), Some(540));
        draft.notes = "NOT_FOR_CLOCK".into();
        draft.location = "NOT_FOR_CLOCK".into();
        draft.summary = if private { "NOT_FOR_CLOCK" } else { "Review" }.into();
        if !private {
            draft.repeat = Repeat::Custom("FREQ=WEEKLY;COUNT=2".into());
        }
        let mut event = event::create(&draft, &glib::TimeZone::utc());
        if private {
            event.set("CLASS", "", "PRIVATE");
        }
        eds.create(Kind::Events, &uid, &event.serialize()).unwrap();
    }
    let expected = json!([
        [7, 540, 600, false, "Review"],
        [8, 540, 600, false, null],
        [14, 540, 600, false, "Review"]
    ]);
    assert_eq!(page(), expected);
    eds.set_shown(Kind::Events, &calendar, false).unwrap();
    let hidden = source(&eds, &uid, false);
    assert_eq!(page(), json!([]));
    eds.set_shown(Kind::Events, &hidden, true).unwrap();
    source(&eds, &uid, true);
    assert_eq!(page(), expected);

    let launch = |day: &str| {
        let mut cmd = Command::new(CALENDAR);
        cmd.args(["--day", day]);
        cmd
    };
    assert!(!launch("20270229").status().unwrap().success());
    for args in [
        vec!["--new-event"],
        vec!["--new-event", "20270229"],
        vec!["--new-event", "20270104", "file.ics"],
    ] {
        assert!(!Command::new(CALENDAR)
            .args(args)
            .status()
            .unwrap()
            .success());
    }
    let mut first = launch("20270104").spawn().unwrap();
    let owned = Command::new("gdbus")
        .args([
            "wait",
            "--session",
            "--timeout",
            "15",
            "os.nodalix.Calendar",
        ])
        .status()
        .unwrap();
    assert!(owned.success());
    let second = launch("20270111").output().unwrap();
    assert!(second.status.success());
    assert!(!String::from_utf8_lossy(&second.stderr).contains("os.nodalix.Calendar:"));
    let draft = Command::new(CALENDAR)
        .args(["--new-event", "20270105"])
        .output()
        .unwrap();
    assert!(draft.status.success());
    assert!(!String::from_utf8_lossy(&draft.stderr).contains("os.nodalix.Calendar:"));
    assert_eq!(page(), expected);
    assert!(first.try_wait().unwrap().is_none());
    first.kill().unwrap();
    first.wait().unwrap();
}
