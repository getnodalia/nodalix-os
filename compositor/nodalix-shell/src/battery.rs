// SPDX-License-Identifier: GPL-3.0-or-later
//! The computer's battery, as the kernel tells of it.

use std::path::Path;

/// Where the kernel lists the power supplies.
pub const SUPPLIES: &str = "/sys/class/power_supply";

/// The first battery of the computer itself, from a folder like `/sys/class/power_supply`.
pub fn battery(folder: &Path) -> Option<(u8, bool)> {
    let read = |path: &Path| std::fs::read_to_string(path).unwrap_or_default();
    let mut supplies: Vec<_> = std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .collect();
    supplies.sort();
    supplies
        .into_iter()
        .filter(|path| {
            read(&path.join("type")).trim() == "Battery"
                && read(&path.join("scope")).trim() != "Device"
        })
        .find_map(|path| {
            let percent: u8 = read(&path.join("capacity")).trim().parse().ok()?;
            let charging = read(&path.join("status")).trim() == "Charging";
            Some((percent.min(100), charging))
        })
}
