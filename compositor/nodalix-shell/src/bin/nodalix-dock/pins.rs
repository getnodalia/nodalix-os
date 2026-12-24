// SPDX-License-Identifier: GPL-3.0-or-later
//! The pinned applications, kept where the desktop keeps its favourites, so that whoever
//! comes from GNOME Shell finds theirs.

use std::{
    io::{BufRead, BufReader},
    os::unix::process::CommandExt,
    process::{Child, Command, Stdio},
};

use nodalix_shell::toolkit::reexports::calloop::channel::{Channel, Sender, channel};

use crate::model;

const SCHEMA: &str = "org.gnome.shell";
const KEY: &str = "favorite-apps";
const PATH: &str = "/org/gnome/shell/favorite-apps";

fn answer(program: &str, arguments: &[&str]) -> Option<String> {
    let output = Command::new(program).args(arguments).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    (output.status.success() && !text.trim().is_empty()).then_some(text)
}

/// The pinned desktop ids. Without GNOME's schema the stored value is read as it is.
pub fn read() -> Vec<String> {
    answer("gsettings", &["get", SCHEMA, KEY])
        .or_else(|| answer("dconf", &["read", PATH]))
        .map(|text| model::pinned(&text))
        .unwrap_or_default()
}

pub fn write(pins: &[String]) {
    let value = model::written(pins);
    let done = answer("gsettings", &["list-keys", SCHEMA]).is_some();
    let status = if done {
        Command::new("gsettings")
            .args(["set", SCHEMA, KEY, &value])
            .status()
    } else {
        Command::new("dconf").args(["write", PATH, &value]).status()
    };
    if !status.is_ok_and(|status| status.success()) {
        tracing::warn!("could not keep the pinned applications");
    }
}

/// The program that tells of changes to the pins. It ends with the dock.
pub struct Watch(Child);

impl Drop for Watch {
    fn drop(&mut self) {
        // It may have ended already; there is nothing to do about either.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Says something on the channel each time the pins change.
pub fn watch() -> Option<(Watch, Channel<()>)> {
    let known = answer("gsettings", &["list-keys", SCHEMA]).is_some();
    let mut command = if known {
        let mut command = Command::new("gsettings");
        command.args(["monitor", SCHEMA, KEY]);
        command
    } else {
        let mut command = Command::new("dconf");
        command.args(["watch", PATH]);
        command
    };
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(|error| tracing::warn!(%error, "the pins are not watched"))
        .ok()?;
    let lines = child.stdout.take()?;
    let (sender, channel): (Sender<()>, Channel<()>) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(lines).lines() {
            if line.is_err() || sender.send(()).is_err() {
                break;
            }
        }
    });
    Some((Watch(child), channel))
}
