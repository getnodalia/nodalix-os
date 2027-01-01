// SPDX-License-Identifier: GPL-3.0-or-later
//! What the machine is doing and how it is told to do otherwise: sound through PipeWire,
//! networks through NetworkManager, Bluetooth, the battery, the screen's light and power.

#[cfg(test)]
use std::path::Path;

pub use nodalix_shell::{
    battery::battery,
    bluetooth,
    devices::{backlight, volume},
    secret::Secret,
    wifi,
};

use crate::{
    mixer::{App, Change, Sink, Target},
    sound::Devices,
};

/// A list refresh may arrive after a newer slider drag or route change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Revision {
    devices: u64,
    speaker: u64,
    pub mixer: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// From 0 to 1, and whether it is silenced.
    pub volume: Option<(f32, bool)>,
    /// The device, its light and the most it takes.
    pub brightness: Option<(String, u32, u32)>,
    /// The keyboard LED is independent and can be turned off.
    pub keyboard: Option<(String, u32, u32)>,
    /// Whether Wi-Fi is on, where there is Wi-Fi.
    pub wifi: Option<bool>,
    /// The connection in use: its name, and whether it goes by cable.
    pub network: Option<(String, bool)>,
    pub bluetooth: Option<bool>,
    pub sharing: Option<bool>,
    pub share_error: bool,
    pub share_pending: bool,
    /// Percent, and whether it is charging.
    pub battery: Option<(u8, bool)>,
    pub profile: Option<String>,
    pub dark: bool,
    pub quiet: bool,
    pub quiet_changed: bool,
    /// Confirmed by the compositor. Hide the control until the protocol answers.
    pub mosaic: Option<bool>,
    /// Leaving only makes sense when the engine is the session.
    pub session: bool,
    /// Where the sound can go and come from.
    pub sound: Devices,
    pub playback: Vec<App>,
    pub sinks: Vec<Sink>,
    pub mixer_failed: bool,
    pub revision: Revision,
    /// Confirmed gain and mute of the selected input only.
    pub microphone: Option<(f32, bool)>,
    pub mic_pending: bool,
    pub mic_failed: bool,
    /// The networks in reach and the paired devices, once they have been looked for.
    pub networks: Option<Vec<wifi::Network>>,
    pub paired: Option<Vec<bluetooth::Device>>,
    /// The network or device being connected to, and the network that would not have us.
    pub busy: Option<String>,
    pub failed: Option<String>,
}

/// What is found out while the card is open.
#[derive(Debug)]
pub enum News {
    Network(Option<bool>, Option<(String, bool)>),
    Bluetooth(Option<bool>),
    Profile(Option<String>),
    Quiet(bool),
    KeyboardFailed {
        device: String,
        value: u32,
        current: Option<(String, u32, u32)>,
    },
    /// Where the sound can go, and how loud it is where it goes now.
    Sound {
        revision: Revision,
        devices: Devices,
        volume: Option<(f32, bool)>,
        microphone: Option<(f32, bool)>,
        mic_failed: bool,
    },
    Speaker(Revision, Option<(f32, bool)>),
    Mixer(u64, Vec<App>, Vec<Sink>, bool),
    Networks(Vec<wifi::Network>),
    Sharing(Option<bool>, bool),
    /// A network has let us in or not, and what is used now.
    Joined {
        refused: Option<String>,
        network: Option<(String, bool)>,
        found: Vec<wifi::Network>,
    },
    Paired(Vec<bluetooth::Device>),
}

/// The lists that are only looked for when opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    Sound,
    Networks,
    Devices,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Volume(f32),
    /// A drag that starts while muted. Set the new level before restoring sound.
    RestoreVolume(f32),
    Mic(u32, bool),
    Mix(Target, Change),
    Route(Target, Sink),
    RefreshMixer,
    Mute(bool),
    Brightness(String, u32),
    KeyboardLight(String, u32),
    Wifi(bool),
    Bluetooth(bool),
    Sharing(bool),
    Send,
    Dark(bool),
    Quiet(bool),
    /// Request an explicit target over Wayland, never a blind toggle.
    Mosaic(bool),
    Profile(String),
    Look(List),
    Output(u32),
    Input(u32),
    /// A network, with its password when one has been written.
    Join(String, Option<Secret>),
    /// A device, to connect or to let go.
    Connect(String, bool),
    Settings,
    Multitasking,
    Power(Power),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    Lock,
    Suspend,
    Restart,
    Off,
    LogOut,
}

impl Status {
    pub fn hear(&mut self, news: News) {
        match news {
            News::Sharing(state, failed) => {
                self.sharing = state;
                self.share_error = failed;
                self.share_pending = false;
            }
            News::Network(wifi, active) => {
                self.wifi = wifi;
                self.network = active;
            }
            News::Bluetooth(on) => self.bluetooth = on,
            News::Profile(profile) => self.profile = profile,
            News::Quiet(on) => {
                if !self.quiet_changed {
                    self.quiet = on;
                }
            }
            News::KeyboardFailed {
                device,
                value,
                current,
            } => {
                // A failed request must not jump over a more recent drag.
                if let Some((name, level, _)) = &self.keyboard
                    && *name == device
                    && *level == value
                {
                    self.keyboard = current;
                }
            }
            News::Sound {
                revision,
                devices,
                volume,
                microphone,
                mic_failed,
            } => {
                if revision.devices == self.revision.devices {
                    self.sound = devices;
                    self.microphone = microphone;
                    self.mic_pending = false;
                    self.mic_failed = mic_failed;
                }
                if revision.speaker == self.revision.speaker {
                    self.volume = volume.or(self.volume);
                }
            }
            News::Mixer(revision, apps, sinks, failed) => {
                if revision == self.revision.mixer {
                    self.playback = apps;
                    self.sinks = sinks;
                    self.mixer_failed |= failed;
                }
            }
            News::Speaker(revision, volume) => {
                if revision.speaker == self.revision.speaker {
                    self.volume = volume.or(self.volume);
                }
            }
            News::Networks(found) => self.networks = Some(found),
            News::Joined {
                refused,
                network,
                found,
            } => {
                self.busy = None;
                self.failed = refused;
                self.network = network;
                self.networks = Some(found);
            }
            News::Paired(devices) => {
                self.busy = None;
                self.paired = Some(devices);
            }
        }
    }

    /// Shows what has been asked for without waiting to be told of it.
    pub fn take(&mut self, action: &Action) {
        match action {
            Action::Volume(level) | Action::RestoreVolume(level) => {
                self.revision.speaker += 1;
                self.volume = Some((*level, false));
            }
            Action::Mute(on) => {
                self.revision.speaker += 1;
                self.volume = self.volume.map(|(level, _)| (level, *on));
            }
            Action::RefreshMixer => {}
            Action::Route(..) => {
                // Show the actual destination until the server confirms the move.
                self.revision.mixer += 1;
                self.mixer_failed = false;
            }
            Action::Mix(target, change) => {
                self.revision.mixer += 1;
                self.mixer_failed = false;
                // Keep mute tied to confirmed playback state while dragging.
                if let Change::Volume(percent) = change
                    && let Some(app) = self.playback.iter_mut().find(|app| &app.target == target)
                {
                    app.percent = *percent;
                }
            }
            Action::Mic(..) => {
                // In particular, never report a microphone as muted before confirmation.
                self.revision.devices += 1;
                self.mic_pending = true;
                self.mic_failed = false;
            }
            Action::Brightness(_, value) => {
                if let Some((_, light, _)) = &mut self.brightness {
                    *light = *value;
                }
            }
            Action::KeyboardLight(device, value) => {
                if let Some((name, light, most)) = &mut self.keyboard
                    && name == device
                {
                    *light = (*value).min(*most);
                }
            }
            Action::Wifi(on) => {
                self.wifi = Some(*on);
                // A cable stays; Wi-Fi's own connection goes with it.
                if !on && matches!(self.network, Some((_, false))) {
                    self.network = None;
                }
            }
            Action::Sharing(_) => self.share_pending = true,
            Action::Send | Action::Mosaic(_) => {}
            Action::Bluetooth(on) => self.bluetooth = Some(*on),
            Action::Dark(on) => self.dark = *on,
            Action::Quiet(on) => {
                self.quiet_changed = true;
                self.quiet = *on;
            }
            Action::Profile(name) => self.profile = Some(name.clone()),
            Action::Output(id) => {
                self.revision.devices += 1;
                self.revision.speaker += 1;
                choose(&mut self.sound.outputs, *id);
            }
            Action::Input(id) => {
                self.revision.devices += 1;
                self.microphone = None;
                self.mic_failed = false;
                choose(&mut self.sound.inputs, *id);
            }
            Action::Look(List::Sound) => {
                self.revision.mixer += 1;
                self.playback.clear();
                self.sinks.clear();
                self.mixer_failed = false;
                self.revision.devices += 1;
                self.microphone = None;
                self.mic_failed = false;
            }
            Action::Join(name, _) => {
                self.busy = Some(name.clone());
                self.failed = None;
            }
            Action::Connect(path, _) => self.busy = Some(path.clone()),
            Action::Look(_) | Action::Settings | Action::Multitasking | Action::Power(_) => {}
        }
    }
}

fn choose(devices: &mut [crate::sound::Device], id: u32) {
    for device in devices {
        device.current = device.id == id;
    }
}

/// Adds an action to those waiting, over an earlier one of the same kind.
pub fn queue(waiting: &mut Vec<Action>, action: Action) {
    // Never move a volume change across a change of sink, or a microphone
    // action across a change of source.
    let boundary = |a: &Action| {
        matches!(
            a,
            Action::RestoreVolume(_)
                | Action::Output(_)
                | Action::Input(_)
                | Action::Mic(..)
                | Action::Route(..)
                | Action::Mix(_, Change::Mute(_))
        )
    };
    if boundary(&action) {
        waiting.push(action);
        return;
    }
    let kind = std::mem::discriminant(&action);
    match waiting
        .iter_mut()
        .rev()
        .take_while(|a| !boundary(a))
        .find(|known| match (&**known, &action) {
            (Action::Look(a), Action::Look(b)) => a == b,
            (Action::Mix(a, _), Action::Mix(b, _)) => a == b,
            (Action::KeyboardLight(a, _), Action::KeyboardLight(b, _))
            | (Action::Brightness(a, _), Action::Brightness(b, _)) => a == b,
            _ => std::mem::discriminant(*known) == kind,
        }) {
        Some(known) => *known = action,
        None => waiting.push(action),
    }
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

/// The program that carries an action out, where one does.
pub fn command(action: &Action, session: Option<&str>) -> Option<Vec<String>> {
    let on_off = |on: bool| if on { "on" } else { "off" };
    let words: Vec<String> = match action {
        Action::Volume(level) | Action::RestoreVolume(level) => vec![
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
        Action::Mic(id, on) => vec![
            "wpctl".into(),
            "set-mute".into(),
            id.to_string(),
            u8::from(*on).to_string(),
        ],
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
        Action::Output(id) | Action::Input(id) => {
            vec!["wpctl".into(), "set-default".into(), id.to_string()]
        }
        Action::Settings => vec!["nodalix-settings".into()],
        Action::Multitasking => nodalix_shell::multitasking_command().into(),
        Action::Power(Power::Lock) => vec!["nodalix-lock".into()],
        Action::Power(Power::Suspend) => ["systemctl", "suspend"].map(String::from).into(),
        Action::Power(Power::Restart) => ["systemctl", "reboot"].map(String::from).into(),
        Action::Power(Power::Off) => ["systemctl", "poweroff"].map(String::from).into(),
        Action::Power(Power::LogOut) => vec![
            "loginctl".into(),
            "terminate-session".into(),
            session?.to_owned(),
        ],
        // Asked over the bus or of the machine, not by running one program.
        Action::Mix(..)
        | Action::Route(..)
        | Action::RefreshMixer
        | Action::Mosaic(_)
        | Action::Sharing(_)
        | Action::Send
        | Action::Brightness(..)
        | Action::KeyboardLight(..)
        | Action::Look(_)
        | Action::Join(..)
        | Action::Connect(..) => {
            return None;
        }
    };
    Some(words)
}

/// Execute the second step only after the new level is known to have been accepted.
pub fn set_speaker(action: &Action, mut run: impl FnMut(&Action) -> bool) -> bool {
    run(action) && (!matches!(action, Action::RestoreVolume(_)) || run(&Action::Mute(false)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_radio_does_not_hold_or_reset_the_speaker() {
        let mut status = Status::default();
        status.hear(News::Speaker(Revision::default(), Some((0.3, false))));
        assert_eq!(status.volume, Some((0.3, false)));
        assert_eq!(status.bluetooth, None);
        status.take(&Action::Volume(0.7));
        status.take(&Action::Quiet(true));
        status.hear(News::Bluetooth(Some(true)));
        status.hear(News::Quiet(false));
        assert_eq!(status.volume, Some((0.7, false)));
        assert!(status.quiet && status.bluetooth == Some(true));
    }

    #[test]
    fn each_keyboard_only_keeps_its_latest_request() {
        let keyboard = |level| Action::KeyboardLight("kbd_backlight".into(), level);
        let other = Action::KeyboardLight("usb::kbd_backlight".into(), 2);
        let display = Action::Brightness("panel".into(), 1);
        let mut waiting = vec![keyboard(1), display.clone()];
        queue(&mut waiting, other.clone());
        queue(&mut waiting, keyboard(0));
        assert_eq!(waiting, [keyboard(0), display, other]);
        let mut status = Status {
            keyboard: Some(("kbd_backlight".into(), 2, 3)),
            ..Status::default()
        };
        status.take(&keyboard(1));
        status.take(&keyboard(0));
        let failed = |value, current| News::KeyboardFailed {
            device: "kbd_backlight".into(),
            value,
            current,
        };
        status.hear(failed(1, None));
        assert_eq!(status.keyboard, Some(("kbd_backlight".into(), 0, 3)));
        status.hear(failed(0, Some(("kbd_backlight".into(), 2, 3))));
        assert_eq!(status.keyboard, Some(("kbd_backlight".into(), 2, 3)));
        status.take(&keyboard(3));
        status.hear(failed(3, None));
        assert_eq!(status.keyboard, None);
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
    fn the_battery_is_read_from_the_system() {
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

        std::fs::remove_dir_all(root).expect("cleaned up");
    }

    #[test]
    fn input_events_coalesce_without_swallowing_other_lists() {
        let mut waiting = vec![Action::Look(List::Networks)];
        for _ in 0..50 {
            queue(&mut waiting, Action::Look(List::Sound));
        }
        queue(&mut waiting, Action::Look(List::Devices));
        assert_eq!(
            waiting,
            [
                Action::Look(List::Networks),
                Action::Look(List::Sound),
                Action::Look(List::Devices)
            ]
        );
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
    fn what_is_found_out_ends_the_waiting() {
        let mut status = Status {
            volume: Some((0.5, false)),
            ..Status::default()
        };
        status.take(&Action::Join("Casa".into(), None));
        assert_eq!(status.busy.as_deref(), Some("Casa"));
        status.hear(News::Joined {
            refused: Some("Casa".into()),
            network: None,
            found: Vec::new(),
        });
        assert_eq!(
            (status.busy.clone(), status.failed.clone()),
            (None, Some("Casa".into()))
        );
        // Trying again forgets that it failed.
        status.take(&Action::Join("Casa".into(), None));
        assert_eq!(status.failed, None);
        status.take(&Action::Connect("/a".into(), true));
        status.hear(News::Paired(Vec::new()));
        assert_eq!(status.busy, None);
        // A new output may come without saying its volume.
        status.hear(News::Sound {
            revision: status.revision,
            devices: Devices::default(),
            volume: None,
            microphone: None,
            mic_failed: false,
        });
        assert_eq!(status.volume, Some((0.5, false)));
    }

    #[test]
    fn multitasking_opens_the_settings_page_without_changing_mosaic() {
        let mut status = Status {
            mosaic: Some(true),
            ..Status::default()
        };
        status.take(&Action::Multitasking);
        assert_eq!(status.mosaic, Some(true));
        assert_eq!(
            command(&Action::Multitasking, None).unwrap(),
            ["nodalix-settings", "--page", "multitasking"]
        );
        assert_eq!(
            command(&Action::Settings, None).unwrap(),
            ["nodalix-settings"]
        );
    }

    #[test]
    fn only_the_compositor_confirms_mosaic_even_if_the_machine_reply_is_late() {
        let mut status = Status::default();
        for confirmed in [Some(false), Some(true), None] {
            status.mosaic = confirmed;
            let request = Action::Mosaic(confirmed != Some(true));
            assert_eq!(command(&request, Some("7")), None);
            status.take(&request);
            assert_eq!(status.mosaic, confirmed);
            status.hear(News::Speaker(Revision::default(), Some((0.8, false))));
            assert_eq!(status.mosaic, confirmed);
            assert_eq!(status.volume, Some((0.8, false)));
        }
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
    fn restoring_sound_sets_the_level_first_and_never_unmutes_on_error() {
        let restore = Action::RestoreVolume(0.25);
        let mut calls = Vec::new();
        assert!(!set_speaker(&restore, |a| {
            calls.push(a.clone());
            false
        }));
        assert_eq!(calls.as_slice(), std::slice::from_ref(&restore));
        calls.clear();
        assert!(set_speaker(&restore, |a| {
            calls.push(a.clone());
            true
        }));
        assert_eq!(calls, [restore.clone(), Action::Mute(false)]);
        let mut pending = vec![Action::Volume(0.7), Action::Mute(true)];
        queue(&mut pending, restore.clone());
        queue(&mut pending, Action::Volume(0.4));
        queue(&mut pending, Action::Output(8));
        queue(&mut pending, Action::Volume(0.3));
        assert_eq!(
            pending,
            [
                Action::Volume(0.7),
                Action::Mute(true),
                restore,
                Action::Volume(0.4),
                Action::Output(8),
                Action::Volume(0.3)
            ]
        );
    }

    #[test]
    fn old_replies_cannot_confirm_mute_on_another_input_or_reverse_a_drag() {
        let mut status = Status {
            microphone: Some((0.6, false)),
            ..Status::default()
        };
        let news = |revision| News::Sound {
            revision,
            devices: Devices::default(),
            volume: Some((0.1, false)),
            microphone: Some((0.6, true)),
            mic_failed: false,
        };
        let before = status.revision;
        status.take(&Action::Mic(48, true));
        assert!(status.mic_pending);
        assert_eq!(status.microphone, Some((0.6, false)));
        status.hear(news(before));
        assert!(status.mic_pending);
        let confirmed = status.revision;
        status.take(&Action::Volume(0.8));
        status.hear(news(confirmed));
        assert!(!status.mic_pending);
        assert_eq!(status.volume, Some((0.8, false)));
        assert_eq!(status.microphone, Some((0.6, true)));
        status.take(&Action::Input(52));
        status.hear(news(confirmed));
        assert_eq!(status.microphone, None);
        assert_eq!(
            command(&Action::Mic(52, false), None).unwrap().join(" "),
            "wpctl set-mute 52 0"
        );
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
        assert_eq!(run(Action::Power(Power::Lock)), Some("nodalix-lock".into()));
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
        assert_eq!(run(Action::KeyboardLight("kbd_backlight".into(), 0)), None);
    }
}
