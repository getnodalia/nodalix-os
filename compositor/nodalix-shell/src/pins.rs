// SPDX-License-Identifier: GPL-3.0-or-later
//! Native pins are independent of GNOME Shell. Read old favourites only until the first
//! intentional edit. An explicitly empty list is different from an unset key.

use std::process::Command;

pub const PATH: &str = "/os/nodalix/shell/favorite-apps";
const LEGACY: &str = "/org/gnome/shell/favorite-apps";

fn stored(path: &str) -> Option<String> {
    let output = Command::new("dconf").args(["read", path]).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    output.status.success().then_some(text)
}

fn current() -> Option<String> {
    let value = stored(PATH)?;
    if value.trim().is_empty() {
        stored(LEGACY)
    } else {
        Some(value)
    }
}

pub fn read() -> Vec<String> {
    current()
        .filter(|v| !v.trim().is_empty())
        .map(|v| pinned(&v))
        .unwrap_or_else(defaults)
}

fn change(value: &str, id: &str, wanted: bool) -> Option<(Vec<String>, bool)> {
    if id.is_empty() || id.contains(['\\', '\'', '/']) || id.chars().any(char::is_control) {
        return None;
    }
    let value = value.trim();
    let before = if value.is_empty() {
        defaults()
    } else {
        let pins = pinned(value);
        // Never let an edit replace an unreadable or unfamiliar list.
        if written(&pins) != value && value != "[]" {
            return None;
        }
        pins
    };
    if before.iter().any(|entry| entry == id) == wanted {
        return Some((before, false));
    }
    Some((toggled(&before, id), true))
}

/// Re-read before an edit. A stale selection must never invert somebody
/// else's change or replace a missing favourite with a default.
pub fn set(id: &str, wanted: bool) -> Option<Vec<String>> {
    let (after, changed) = change(&current()?, id, wanted)?;
    (!changed || write(&after)).then_some(after)
}

pub fn write(pins: &[String]) -> bool {
    let value = written(pins);
    if pinned(&value) == pins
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

pub fn defaults() -> Vec<String> {
    [
        "os.nodalix.Archivador",
        "os.nodalix.Terminal",
        "os.nodalix.Settings",
    ]
    .map(String::from)
    .to_vec()
}

/// The desktop ids in a `gsettings` list such as `['a.desktop', 'b.desktop']`.
pub fn pinned(answer: &str) -> Vec<String> {
    answer
        .split('\'')
        .skip(1)
        .step_by(2)
        .map(|file| file.trim_end_matches(".desktop").to_owned())
        .collect()
}

/// The pins after the person pins or unpins an application.
pub fn toggled(pins: &[String], id: &str) -> Vec<String> {
    let mut after: Vec<String> = pins.iter().filter(|pin| *pin != id).cloned().collect();
    if after.len() == pins.len() {
        after.push(id.to_owned());
    }
    after
}

/// The list as `gsettings` reads it.
pub fn written(pins: &[String]) -> String {
    let files: Vec<String> = pins
        .iter()
        .filter(|id| !id.contains(['\'', '\\']))
        .map(|id| format!("'{id}.desktop'"))
        .collect();
    if files.is_empty() {
        "@as []".to_owned()
    } else {
        format!("[{}]", files.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn launcher_edits_preserve_absent_apps_and_never_invert_a_newer_edit() {
        let value = "['one.desktop', 'missing.desktop', 'two.desktop']";
        let (kept, changed) = change(value, "one", true).unwrap();
        assert_eq!(kept, ["one", "missing", "two"]);
        assert!(!changed);
        assert_eq!(change(value, "one", false).unwrap().0, ["missing", "two"]);
        assert_eq!(change("@as []", "one", true).unwrap().0, ["one"]);
        assert_eq!(
            change("", "one", true).unwrap().0.len(),
            defaults().len() + 1
        );
        assert!(change("invalid", "one", true).is_none());
        for id in ["", "a'b", "../bad", "one\nfoo"] {
            assert!(change(value, id, true).is_none());
        }
    }
}
