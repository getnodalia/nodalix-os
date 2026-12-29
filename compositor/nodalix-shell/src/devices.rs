// SPDX-License-Identifier: GPL-3.0-or-later
//! Sound, display backlights and keyboard LEDs.

use std::path::Path;

/// `wpctl get-volume` says "Volume: 0.45", with "[MUTED]" after it when silenced.
pub fn volume(answer: &str) -> Option<(f32, bool)> {
    let rest = answer.trim().strip_prefix("Volume:")?;
    let level: f32 = rest.split_whitespace().next()?.parse().ok()?;
    level
        .is_finite()
        .then(|| (level.clamp(0.0, 1.0), rest.contains("[MUTED]")))
}

/// The first backlight of a folder like `/sys/class/backlight`.
pub fn backlight(folder: &Path) -> Option<(String, u32, u32)> {
    find_light(folder, |_| true)
}

pub const LEDS: &str = "/sys/class/leds";

fn keyboard_led(name: &str) -> bool {
    !name.contains(['/', '\0']) && (name == "kbd_backlight" || name.ends_with(":kbd_backlight"))
}

/// Ignore other LEDs, even on machines where the first entry is a lock indicator.
pub fn keyboard_backlight(folder: &Path) -> Option<(String, u32, u32)> {
    find_light(folder, keyboard_led)
}

fn find_light(folder: &Path, accepts: impl Fn(&str) -> bool) -> Option<(String, u32, u32)> {
    let mut lights: Vec<_> = std::fs::read_dir(folder).ok()?.flatten().collect();
    lights.sort_by_key(std::fs::DirEntry::file_name);
    lights.into_iter().find_map(|light| {
        let device = light.file_name().into_string().ok()?;
        if !accepts(&device) {
            return None;
        }
        let number = |name: &str| {
            std::fs::read_to_string(light.path().join(name))
                .ok()?
                .trim()
                .parse::<u32>()
                .ok()
        };
        let most = number("max_brightness").filter(|most| *most > 0)?;
        let now = number("brightness")?;
        Some((device, now.min(most), most))
    })
}

/// The screen's light is logind's to set, for the session on screen.
pub fn set_light(device: &str, value: u32) -> zbus::Result<()> {
    set_brightness("backlight", device, value)
}

pub fn set_keyboard_light(device: &str, value: u32) -> zbus::Result<()> {
    if !keyboard_led(device) {
        return Err(zbus::Error::Failure("not a keyboard backlight".into()));
    }
    set_brightness("leds", device, value)
}

fn set_brightness(subsystem: &str, device: &str, value: u32) -> zbus::Result<()> {
    zbus::blocking::Connection::system()?.call_method(
        Some("org.freedesktop.login1"),
        "/org/freedesktop/login1/session/auto",
        Some("org.freedesktop.login1.Session"),
        "SetBrightness",
        &(subsystem, device, value),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_volume_is_read_with_its_silence() {
        assert_eq!(volume("Volume: 0.45\n"), Some((0.45, false)));
        assert_eq!(volume("Volume: 1.20 [MUTED]"), Some((1.0, true)));
        assert_eq!(volume("Volume: NaN [MUTED]"), None);
        assert_eq!(volume("Volume: inf"), None);
        assert_eq!(volume("error"), None);
        assert_eq!(volume(""), None);
    }

    #[test]
    fn keyboard_light_skips_indicators_and_broken_devices() {
        let root = std::env::temp_dir().join(format!("nodalix-leds-{}", std::process::id()));
        std::fs::create_dir(&root).expect("a new LED folder");
        let add = |name: &str, now: &str, most: &str| {
            let folder = root.join(name);
            std::fs::create_dir(&folder).expect("device");
            std::fs::write(folder.join("brightness"), now).expect("value");
            std::fs::write(folder.join("max_brightness"), most).expect("range");
        };
        for name in [
            "input3::capslock",
            "rgb:kbd_backlight_mute",
            "notkbd_backlight",
        ] {
            add(name, "1", "3");
            assert!(set_keyboard_light(name, 0).is_err());
        }
        assert!(!keyboard_led("../other:kbd_backlight"));
        add("a::kbd_backlight", "1", "0");
        add("b::kbd_backlight", "-1", "3");
        assert_eq!(keyboard_backlight(&root), None);
        add("kbd_backlight", "0\n", "1\n");
        assert_eq!(
            keyboard_backlight(&root),
            Some(("kbd_backlight".into(), 0, 1))
        );
        add("c::kbd_backlight", "8", "3");
        assert_eq!(
            keyboard_backlight(&root),
            Some(("c::kbd_backlight".into(), 3, 3))
        );
        std::fs::remove_dir_all(root).expect("cleaned up");
    }

    #[test]
    fn the_light_is_read_from_the_system() {
        let root = std::env::temp_dir().join(format!("nodalix-light-{}", std::process::id()));
        let panel = root.join("panel");
        assert_eq!(backlight(&root.join("none")), None);
        std::fs::create_dir_all(&panel).expect("a folder");
        std::fs::write(panel.join("brightness"), "300\n").expect("a file");
        std::fs::write(panel.join("max_brightness"), "1200\n").expect("a file");
        assert_eq!(backlight(&root), Some(("panel".into(), 300, 1200)));
        std::fs::remove_dir_all(root).expect("cleaned up");
    }
}
