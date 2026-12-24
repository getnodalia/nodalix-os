// SPDX-License-Identifier: GPL-3.0-or-later
//! What the machine is doing and how it is told to do otherwise: sound through PipeWire,
//! networks through NetworkManager, Bluetooth, the battery, the screen's light and power.

use std::path::Path;

pub use nodalix_shell::battery::battery;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// From 0 to 1, and whether it is silenced.
    pub volume: Option<(f32, bool)>,
    /// The device, its light and the most it takes.
    pub brightness: Option<(String, u32, u32)>,
    /// Whether Wi-Fi is on, where there is Wi-Fi.
    pub wifi: Option<bool>,
    /// The connection in use: its name, and whether it goes by cable.
    pub network: Option<(String, bool)>,
    pub bluetooth: Option<bool>,
    /// Percent, and whether it is charging.
    pub battery: Option<(u8, bool)>,
    pub profile: Option<String>,
    pub dark: bool,
    pub quiet: bool,
    /// Leaving only makes sense when the engine is the session.
    pub session: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Volume(f32),
    Mute(bool),
    Brightness(String, u32),
    Wifi(bool),
    Bluetooth(bool),
    Dark(bool),
    Quiet(bool),
    Profile(String),
    Settings,
    Power(Power),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    Suspend,
    Restart,
    Off,
    LogOut,
}

impl Status {
    /// Shows what has been asked for without waiting to be told of it.
    pub fn take(&mut self, action: &Action) {
        match action {
            Action::Volume(level) => self.volume = Some((*level, false)),
            Action::Mute(on) => self.volume = self.volume.map(|(level, _)| (level, *on)),
            Action::Brightness(_, value) => {
                if let Some((_, light, _)) = &mut self.brightness {
                    *light = *value;
                }
            }
            Action::Wifi(on) => {
                self.wifi = Some(*on);
                // A cable stays; Wi-Fi's own connection goes with it.
                if !on && matches!(self.network, Some((_, false))) {
                    self.network = None;
                }
            }
            Action::Bluetooth(on) => self.bluetooth = Some(*on),
            Action::Dark(on) => self.dark = *on,
            Action::Quiet(on) => self.quiet = *on,
            Action::Profile(name) => self.profile = Some(name.clone()),
            Action::Settings | Action::Power(_) => {}
        }
    }
}

/// Adds an action to those waiting, over an earlier one of the same kind.
pub fn queue(waiting: &mut Vec<Action>, action: Action) {
    let kind = std::mem::discriminant(&action);
    match waiting
        .iter_mut()
        .find(|known| std::mem::discriminant(*known) == kind)
    {
        Some(known) => *known = action,
        None => waiting.push(action),
    }
}

/// `wpctl get-volume` says "Volume: 0.45", with "[MUTED]" after it when silenced.
pub fn volume(answer: &str) -> Option<(f32, bool)> {
    let rest = answer.trim().strip_prefix("Volume:")?;
    let level: f32 = rest.split_whitespace().next()?.parse().ok()?;
    Some((level.clamp(0.0, 1.0), rest.contains("[MUTED]")))
}

/// The connection in use, out of `nmcli -t -f TYPE,STATE,CONNECTION device`. A cable goes
/// before Wi-Fi.
pub fn network(answer: &str) -> (bool, Option<(String, bool)>) {
    let mut wifi = false;
    let mut used: Option<(String, bool)> = None;
    for line in answer.lines() {
        let mut fields = line.splitn(3, ':');
        let (Some(kind), Some(state), Some(name)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        wifi |= kind == "wifi";
        let cable = kind == "ethernet";
        if (cable || kind == "wifi") && state.starts_with("connected") && (cable || used.is_none())
        {
            used = Some((name.replace("\\:", ":").replace("\\\\", "\\"), cable));
        }
    }
    (wifi, used)
}

/// The next of the power profiles.
pub fn next_profile(now: &str) -> &'static str {
    match now {
        "balanced" => "performance",
        "performance" => "power-saver",
        _ => "balanced",
    }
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

/// The program that carries an action out, where one does.
pub fn command(action: &Action, session: Option<&str>) -> Option<Vec<String>> {
    let on_off = |on: bool| if on { "on" } else { "off" };
    let words: Vec<String> = match action {
        Action::Volume(level) => vec![
            "wpctl".into(),
            "set-volume".into(),
            "@DEFAULT_AUDIO_SINK@".into(),
            format!("{:.2}", level.clamp(0.0, 1.0)),
        ],
        Action::Mute(on) => ["wpctl", "set-mute", "@DEFAULT_AUDIO_SINK@"]
            .into_iter()
            .map(String::from)
            .chain([u8::from(*on).to_string()])
            .collect(),
        Action::Wifi(on) => ["nmcli", "radio", "wifi", on_off(*on)]
            .map(String::from)
            .into(),
        Action::Bluetooth(on) => ["bluetoothctl", "power", on_off(*on)]
            .map(String::from)
            .into(),
        Action::Dark(on) => [
            "gsettings",
            "set",
            "org.gnome.desktop.interface",
            "color-scheme",
            if *on { "prefer-dark" } else { "default" },
        ]
        .map(String::from)
        .into(),
        Action::Quiet(on) => [
            "gsettings",
            "set",
            "org.gnome.desktop.notifications",
            "show-banners",
            if *on { "false" } else { "true" },
        ]
        .map(String::from)
        .into(),
        Action::Profile(name) => vec!["powerprofilesctl".into(), "set".into(), name.clone()],
        Action::Settings => vec!["nodalix-settings".into()],
        Action::Power(Power::Suspend) => ["systemctl", "suspend"].map(String::from).into(),
        Action::Power(Power::Restart) => ["systemctl", "reboot"].map(String::from).into(),
        Action::Power(Power::Off) => ["systemctl", "poweroff"].map(String::from).into(),
        Action::Power(Power::LogOut) => vec![
            "loginctl".into(),
            "terminate-session".into(),
            session?.to_owned(),
        ],
        Action::Brightness(..) => return None,
    };
    Some(words)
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
    fn a_cable_goes_before_wifi_and_names_keep_their_colons() {
        let both = "wifi:connected:Casa\\: 5G\nethernet:connected:Cable\nloopback:connected:lo\n";
        assert_eq!(network(both), (true, Some(("Cable".into(), true))));
        assert_eq!(
            network("wifi:connected:Casa\\: 5G\n"),
            (true, Some(("Casa: 5G".into(), false)))
        );
        assert_eq!(network("wifi:disconnected:\n"), (true, None));
        assert_eq!(network("ethernet:unavailable:\n"), (false, None));
    }

    #[test]
    fn the_profiles_go_round() {
        assert_eq!(next_profile("power-saver"), "balanced");
        assert_eq!(next_profile("balanced"), "performance");
        assert_eq!(next_profile("performance"), "power-saver");
        assert_eq!(next_profile("?"), "balanced");
    }

    fn put(folder: &Path, files: &[(&str, &str)]) {
        std::fs::create_dir_all(folder).expect("a folder");
        for (name, text) in files {
            std::fs::write(folder.join(name), text).expect("a file");
        }
    }

    #[test]
    fn the_battery_and_the_light_are_read_from_the_system() {
        let root = std::env::temp_dir().join(format!("nodalix-power-{}", std::process::id()));
        // A mouse has a battery too, which is not the computer's.
        put(
            &root.join("supply/hid"),
            &[
                ("type", "Battery\n"),
                ("scope", "Device\n"),
                ("capacity", "9"),
            ],
        );
        put(&root.join("supply/AC"), &[("type", "Mains\n")]);
        assert_eq!(battery(&root.join("supply")), None);
        put(
            &root.join("supply/BAT0"),
            &[
                ("type", "Battery\n"),
                ("capacity", "87\n"),
                ("status", "Charging\n"),
            ],
        );
        assert_eq!(battery(&root.join("supply")), Some((87, true)));

        assert_eq!(backlight(&root.join("light")), None);
        put(
            &root.join("light/panel"),
            &[("brightness", "300\n"), ("max_brightness", "1200\n")],
        );
        assert_eq!(
            backlight(&root.join("light")),
            Some(("panel".into(), 300, 1200))
        );
        std::fs::remove_dir_all(root).expect("cleaned up");
    }

    #[test]
    fn only_the_latest_of_a_dragged_slider_waits() {
        let mut waiting = vec![Action::Volume(0.1)];
        queue(&mut waiting, Action::Volume(0.2));
        queue(&mut waiting, Action::Mute(true));
        queue(&mut waiting, Action::Volume(0.3));
        assert_eq!(waiting, [Action::Volume(0.3), Action::Mute(true)]);
    }

    #[test]
    fn what_is_asked_shows_at_once() {
        let mut status = Status {
            volume: Some((0.5, true)),
            brightness: Some(("panel".into(), 500, 1000)),
            wifi: Some(true),
            network: Some(("Casa".into(), false)),
            bluetooth: Some(false),
            ..Status::default()
        };
        // Moving the volume also ends the silence.
        status.take(&Action::Volume(0.8));
        assert_eq!(status.volume, Some((0.8, false)));
        status.take(&Action::Brightness("panel".into(), 100));
        assert_eq!(status.brightness, Some(("panel".into(), 100, 1000)));
        status.take(&Action::Wifi(false));
        assert_eq!((status.wifi, status.network.clone()), (Some(false), None));
        status.take(&Action::Bluetooth(true));
        status.take(&Action::Dark(true));
        status.take(&Action::Quiet(true));
        status.take(&Action::Profile("performance".into()));
        assert_eq!(status.bluetooth, Some(true));
        assert!(status.dark && status.quiet);
        assert_eq!(status.profile.as_deref(), Some("performance"));
    }

    #[test]
    fn each_action_has_its_program() {
        let run = |action| command(&action, Some("7")).map(|all| all.join(" "));
        assert_eq!(
            run(Action::Volume(0.5)),
            Some("wpctl set-volume @DEFAULT_AUDIO_SINK@ 0.50".into())
        );
        assert_eq!(
            run(Action::Mute(true)),
            Some("wpctl set-mute @DEFAULT_AUDIO_SINK@ 1".into())
        );
        assert_eq!(
            run(Action::Wifi(false)),
            Some("nmcli radio wifi off".into())
        );
        assert_eq!(
            run(Action::Bluetooth(true)),
            Some("bluetoothctl power on".into())
        );
        assert_eq!(
            run(Action::Power(Power::Off)),
            Some("systemctl poweroff".into())
        );
        assert_eq!(
            run(Action::Power(Power::LogOut)),
            Some("loginctl terminate-session 7".into())
        );
        // Without knowing the session there is nothing safe to end.
        assert_eq!(command(&Action::Power(Power::LogOut), None), None);
        // The light is asked of logind over the bus, not of a program.
        assert_eq!(run(Action::Brightness("panel".into(), 3)), None);
    }
}
