// SPDX-License-Identifier: GPL-3.0-or-later
//! What the desktop's settings say about locking by itself.

use std::time::Duration;

/// How long with nobody there before the screen goes dark, from
/// `org.gnome.desktop.session idle-delay` as `gsettings get` prints it, such as "uint32 300",
/// where 0 is never. Where it cannot be read, five minutes.
pub fn delay(idle_delay: Option<&str>) -> Option<Duration> {
    let seconds = idle_delay
        .and_then(|answer| answer.trim().strip_prefix("uint32 "))
        .and_then(|number| number.parse().ok())
        .unwrap_or(300);
    (seconds > 0).then(|| Duration::from_secs(seconds))
}

/// Whether going dark also locks: `org.gnome.desktop.screensaver lock-enabled`. It does
/// unless the setting says it does not.
pub fn locks(lock_enabled: Option<&str>) -> bool {
    lock_enabled.is_none_or(|answer| answer.trim() != "false")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_says_when_to_go_dark_and_whether_to_lock() {
        let after = |seconds| Some(Duration::from_secs(seconds));
        assert_eq!(delay(Some("uint32 600\n")), after(600));
        assert_eq!(delay(Some("uint32 0")), None);
        assert!(locks(Some("true\n")));
        assert!(!locks(Some("false\n")));
        // With no settings the screen is still not left open.
        assert_eq!(delay(None), after(300));
        assert_eq!(delay(Some("nonsense")), after(300));
        assert!(locks(None));
    }
}
