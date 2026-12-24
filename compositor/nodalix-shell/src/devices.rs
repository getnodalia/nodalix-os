// SPDX-License-Identifier: GPL-3.0-or-later
//! The sound and the screen's light: how they stand and how the light is set.

use std::path::Path;

/// `wpctl get-volume` says "Volume: 0.45", with "[MUTED]" after it when silenced.
pub fn volume(answer: &str) -> Option<(f32, bool)> {
    let rest = answer.trim().strip_prefix("Volume:")?;
    let level: f32 = rest.split_whitespace().next()?.parse().ok()?;
    Some((level.clamp(0.0, 1.0), rest.contains("[MUTED]")))
}

/// The first backlight of a folder like `/sys/class/backlight`.
pub fn backlight(folder: &Path) -> Option<(String, u32, u32)> {
    let mut lights: Vec<_> = std::fs::read_dir(folder).ok()?.flatten().collect();
    lights.sort_by_key(std::fs::DirEntry::file_name);
    lights.into_iter().find_map(|light| {
        let number = |name: &str| {
            std::fs::read_to_string(light.path().join(name))
                .ok()?
                .trim()
                .parse::<u32>()
                .ok()
        };
        let most = number("max_brightness").filter(|most| *most > 0)?;
        let now = number("brightness")?;
        Some((light.file_name().into_string().ok()?, now.min(most), most))
    })
}

/// The screen's light is logind's to set, for the session on screen.
pub fn set_light(device: &str, value: u32) -> zbus::Result<()> {
    zbus::blocking::Connection::system()?.call_method(
        Some("org.freedesktop.login1"),
        "/org/freedesktop/login1/session/auto",
        Some("org.freedesktop.login1.Session"),
        "SetBrightness",
        &("backlight", device, value),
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
        assert_eq!(volume("error"), None);
        assert_eq!(volume(""), None);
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
