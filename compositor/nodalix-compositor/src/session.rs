// SPDX-License-Identifier: GPL-3.0-or-later
//! At a login the engine tells the rest of the user's session where it is, and starts what
//! starts with a desktop: the portals, and the programs set to open at the start.

use std::{process::Command, thread};

/// The unit that stands for this session; installed with it.
const TARGET: &str = "nodalix-next-session.target";

fn words(line: &[&str]) -> Vec<String> {
    line.iter().map(|word| (*word).to_owned()).collect()
}

/// What is run when the engine is ready, in this order.
fn begin(socket: &str, x11: Option<&str>) -> Vec<Vec<String>> {
    let mut environment = words(&["dbus-update-activation-environment", "--systemd"]);
    environment.push(format!("WAYLAND_DISPLAY={socket}"));
    if let Some(x11) = x11 {
        environment.push(format!("DISPLAY={x11}"));
    }
    environment.extend(words(&[
        "XDG_CURRENT_DESKTOP=Nodalix",
        "XDG_SESSION_TYPE=wayland",
    ]));
    vec![
        environment,
        words(&["systemctl", "--user", "--no-block", "start", TARGET]),
    ]
}

/// What is run on the way out.
fn end() -> Vec<Vec<String>> {
    vec![
        words(&["systemctl", "--user", "stop", TARGET]),
        words(&[
            "systemctl",
            "--user",
            "unset-environment",
            "WAYLAND_DISPLAY",
            "DISPLAY",
            "XDG_CURRENT_DESKTOP",
            "XDG_SESSION_TYPE",
        ]),
    ]
}

fn run(steps: &[Vec<String>]) {
    for step in steps {
        let Some((program, arguments)) = step.split_first() else {
            continue;
        };
        match Command::new(program).args(arguments).status() {
            Ok(status) if status.success() => {}
            Ok(status) => tracing::warn!(program, %status, "the session was not told"),
            Err(error) => tracing::warn!(program, %error, "the session was not told"),
        }
    }
}

/// Off the main thread: the programs it wakes up connect to the engine while it runs.
pub fn start(socket: String, x11: Option<String>) {
    let started = thread::Builder::new()
        .name("session".into())
        .spawn(move || run(&begin(&socket, x11.as_deref())));
    if let Err(error) = started {
        tracing::warn!(%error, "the session was not told");
    }
}

pub fn stop() {
    run(&end());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_session_hears_where_the_engine_is_before_anything_starts() {
        let steps = begin("wayland-7", Some(":3"));
        assert_eq!(
            steps[0][..2],
            ["dbus-update-activation-environment", "--systemd"]
        );
        for value in [
            "WAYLAND_DISPLAY=wayland-7",
            "DISPLAY=:3",
            "XDG_CURRENT_DESKTOP=Nodalix",
            "XDG_SESSION_TYPE=wayland",
        ] {
            assert!(steps[0].iter().any(|word| word == value), "{value}");
        }
        assert_eq!(
            steps[1],
            ["systemctl", "--user", "--no-block", "start", TARGET]
        );
        let without = begin("wayland-7", None);
        assert!(!without[0].iter().any(|word| word.starts_with("DISPLAY=")));
    }

    #[test]
    fn on_the_way_out_it_stops_and_forgets() {
        let steps = end();
        assert_eq!(steps[0], ["systemctl", "--user", "stop", TARGET]);
        assert!(steps[1].iter().any(|word| word == "WAYLAND_DISPLAY"));
    }

    #[test]
    fn the_unit_it_starts_is_the_one_installed() {
        let unit = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../data/session/nodalix-next-session.target"
        );
        assert!(std::path::Path::new(unit).is_file());
        assert!(unit.ends_with(TARGET));
    }
}
