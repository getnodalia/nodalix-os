// SPDX-License-Identifier: GPL-3.0-or-later
//! Native pins are independent of GNOME Shell. Read old favourites only until the first
//! intentional edit. An explicitly empty list is different from an unset key.

use std::process::Command;

use nodalix_shell::{
    toolkit::reexports::calloop::channel::Channel,
    watch::{self, Watch},
};

use crate::model;

const PATH: &str = "/os/nodalix/shell/favorite-apps";
const LEGACY: &str = "/org/gnome/shell/favorite-apps";

fn stored(path: &str) -> Option<String> {
    let output = Command::new("dconf").args(["read", path]).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    (output.status.success() && !text.trim().is_empty()).then_some(text)
}

pub fn read() -> Vec<String> {
    stored(PATH)
        .or_else(|| stored(LEGACY))
        .map(|text| model::pinned(&text))
        .unwrap_or_else(model::defaults)
}

pub fn write(pins: &[String]) -> bool {
    let value = model::written(pins);
    if model::pinned(&value) == pins
        && Command::new("dconf")
            .args(["write", PATH, &value])
            .status()
            .is_ok_and(|status| status.success())
    {
        true
    } else {
        tracing::warn!("could not keep the pinned applications");
        false
    }
}

pub fn watch() -> Option<(Watch, Channel<()>)> {
    watch::lines("dconf", &["watch", PATH])
}
