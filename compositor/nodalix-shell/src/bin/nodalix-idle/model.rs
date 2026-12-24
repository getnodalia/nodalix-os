// SPDX-License-Identifier: GPL-3.0-or-later
//! What the desktop's settings say about locking by itself.

use std::time::Duration;

/// How long with nobody there before locking, from the two settings as `gsettings get` prints
/// them: `org.gnome.desktop.session idle-delay`, such as "uint32 300" where 0 is never, and
/// `org.gnome.desktop.screensaver lock-enabled`. Where they cannot be read, five minutes.
pub fn delay(idle_delay: Option<&str>, lock_enabled: Option<&str>) -> Option<Duration> {
    if lock_enabled.is_some_and(|answer| answer.trim() == "false") {
        return None;
    }
    let seconds = idle_delay
        .and_then(|answer| answer.trim().strip_prefix("uint32 "))
        .and_then(|number| number.parse().ok())
        .unwrap_or(300);
    (seconds > 0).then(|| Duration::from_secs(seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_says_when_to_lock() {
        let after = |seconds| Some(Duration::from_secs(seconds));
        assert_eq!(delay(Some("uint32 600\n"), Some("true\n")), after(600));
        assert_eq!(delay(Some("uint32 0"), Some("true")), None);
        assert_eq!(delay(Some("uint32 600"), Some("false")), None);
        // With no settings the screen is still not left open.
        assert_eq!(delay(None, None), after(300));
        assert_eq!(delay(Some("nonsense"), None), after(300));
    }
}
