// SPDX-License-Identifier: GPL-3.0-or-later
//! The pinned applications, kept where the desktop keeps its favourites, so that whoever
//! comes from GNOME Shell finds theirs.

use std::process::Command;

use nodalix_shell::{
    toolkit::reexports::calloop::channel::Channel,
    watch::{self, Watch},
};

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

/// Says something on the channel each time the pins change.
pub fn watch() -> Option<(Watch, Channel<()>)> {
    let known = answer("gsettings", &["list-keys", SCHEMA]).is_some();
    if known {
        watch::lines("gsettings", &["monitor", SCHEMA, KEY])
    } else {
        watch::lines("dconf", &["watch", PATH])
    }
}
