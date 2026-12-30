// SPDX-License-Identifier: GPL-3.0-or-later
//! What the person chose in Settings for the mouse, the touchpad and the hot corner. It is
//! read off the main thread, and again when it changes.

use std::{
    io::{BufRead, BufReader},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
};

use smithay::reexports::{
    calloop::{LoopHandle, channel},
    input::{AccelProfile, ClickMethod, Device, ScrollMethod, SendEventsMode},
};

use crate::State;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Prefs {
    pub hot_corner: bool,
    pub mouse: Mouse,
    pub touchpad: Touchpad,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mouse {
    pub natural: bool,
    /// From -1, slowest, to 1.
    pub speed: f64,
    /// Without acceleration, with it, or as the mouse comes.
    pub flat: Option<bool>,
    pub left_handed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touchpad {
    pub natural: bool,
    pub speed: f64,
    pub tap: bool,
    /// Ignored while typing.
    pub while_typing_off: bool,
    pub two_finger: bool,
    pub edge: bool,
    pub events: Events,
    pub click: Option<Click>,
    pub left_handed: bool,
}

impl Default for Touchpad {
    fn default() -> Self {
        Touchpad {
            natural: true,
            speed: 0.0,
            tap: true,
            while_typing_off: true,
            two_finger: true,
            edge: false,
            events: Events::On,
            click: None,
            left_handed: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Events {
    On,
    Off,
    UnlessMouse,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    Areas,
    Fingers,
}

/// Reads the lines of `gsettings list-recursively`: schema, key and value.
pub fn parse(listed: &str) -> Prefs {
    let mut prefs = Prefs::default();
    // The touchpad's hand can be "as the mouse", which may come later in the list.
    let mut touchpad_hand = None;
    for line in listed.lines() {
        let mut parts = line.splitn(3, ' ');
        let (Some(schema), Some(key), Some(value)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let word = value.trim().trim_matches('\'');
        let yes = word == "true";
        let speed = word
            .parse::<f64>()
            .ok()
            .filter(|speed| (-1.0..=1.0).contains(speed));
        let Some(schema) = schema.strip_prefix("org.gnome.desktop.") else {
            continue;
        };
        let (mouse, pad) = (&mut prefs.mouse, &mut prefs.touchpad);
        match (schema, key) {
            ("interface", "enable-hot-corners") => prefs.hot_corner = yes,
            ("peripherals.mouse", "natural-scroll") => mouse.natural = yes,
            ("peripherals.mouse", "left-handed") => mouse.left_handed = yes,
            ("peripherals.mouse", "speed") => mouse.speed = speed.unwrap_or_default(),
            ("peripherals.mouse", "accel-profile") => {
                mouse.flat = match word {
                    "flat" => Some(true),
                    "adaptive" => Some(false),
                    _ => None,
                }
            }
            ("peripherals.touchpad", "natural-scroll") => pad.natural = yes,
            ("peripherals.touchpad", "speed") => pad.speed = speed.unwrap_or_default(),
            ("peripherals.touchpad", "tap-to-click") => pad.tap = yes,
            ("peripherals.touchpad", "disable-while-typing") => pad.while_typing_off = yes,
            ("peripherals.touchpad", "two-finger-scrolling-enabled") => pad.two_finger = yes,
            ("peripherals.touchpad", "edge-scrolling-enabled") => pad.edge = yes,
            ("peripherals.touchpad", "left-handed") => touchpad_hand = Some(word.to_owned()),
            ("peripherals.touchpad", "send-events") => {
                pad.events = match word {
                    "disabled" => Events::Off,
                    "disabled-on-external-mouse" => Events::UnlessMouse,
                    _ => Events::On,
                }
            }
            ("peripherals.touchpad", "click-method") => {
                pad.click = match word {
                    "areas" => Some(Click::Areas),
                    "fingers" => Some(Click::Fingers),
                    _ => None,
                }
            }
            _ => {}
        }
    }
    prefs.touchpad.left_handed = match touchpad_hand.as_deref() {
        Some("left") => true,
        Some("right") => false,
        _ => prefs.mouse.left_handed,
    };
    prefs
}

/// Sets one device up. What a device cannot do is left alone.
pub fn apply(prefs: &Prefs, device: &mut Device) {
    // Only touchpads can be tapped.
    let touchpad = device.config_tap_finger_count() > 0;
    let (natural, speed, left_handed) = if touchpad {
        let pad = &prefs.touchpad;
        (pad.natural, pad.speed, pad.left_handed)
    } else {
        let mouse = &prefs.mouse;
        (mouse.natural, mouse.speed, mouse.left_handed)
    };
    if device.config_scroll_has_natural_scroll() {
        report(device.config_scroll_set_natural_scroll_enabled(natural));
    }
    if device.config_accel_is_available() {
        report(device.config_accel_set_speed(speed));
    }
    if device.config_left_handed_is_available() {
        report(device.config_left_handed_set(left_handed));
    }
    if !touchpad {
        let profile = match prefs.mouse.flat {
            Some(true) => Some(AccelProfile::Flat),
            Some(false) => Some(AccelProfile::Adaptive),
            None => device.config_accel_default_profile(),
        };
        if let Some(profile) = profile
            && device.config_accel_profiles().contains(&profile)
        {
            report(device.config_accel_set_profile(profile));
        }
        return;
    }
    let pad = &prefs.touchpad;
    report(device.config_tap_set_enabled(pad.tap));
    if device.config_dwt_is_available() {
        report(device.config_dwt_set_enabled(pad.while_typing_off));
    }
    let scroll = if pad.two_finger {
        ScrollMethod::TwoFinger
    } else if pad.edge {
        ScrollMethod::Edge
    } else {
        ScrollMethod::NoScroll
    };
    if scroll == ScrollMethod::NoScroll || device.config_scroll_methods().contains(&scroll) {
        report(device.config_scroll_set_method(scroll));
    }
    let click = match pad.click {
        Some(Click::Areas) => Some(ClickMethod::ButtonAreas),
        Some(Click::Fingers) => Some(ClickMethod::Clickfinger),
        None => device.config_click_default_method(),
    };
    if let Some(click) = click
        && device.config_click_methods().contains(&click)
    {
        report(device.config_click_set_method(click));
    }
    let events = match pad.events {
        Events::On => SendEventsMode::ENABLED,
        Events::Off => SendEventsMode::DISABLED,
        Events::UnlessMouse => SendEventsMode::DISABLED_ON_EXTERNAL_MOUSE,
    };
    if device.config_send_events_modes().contains(events) {
        report(device.config_send_events_set_mode(events));
    }
}

fn report<E: std::fmt::Debug>(result: Result<(), E>) {
    if let Err(error) = result {
        tracing::debug!(?error, "a device would not take a setting");
    }
}

const SCHEMAS: [&str; 3] = [
    "org.gnome.desktop.peripherals.mouse",
    "org.gnome.desktop.peripherals.touchpad",
    "org.gnome.desktop.interface",
];

fn read() -> Prefs {
    let listed: String = SCHEMAS
        .iter()
        .filter_map(|schema| {
            let answer = Command::new("gsettings")
                .args(["list-recursively", schema])
                .output()
                .ok()
                .filter(|answer| answer.status.success())?;
            String::from_utf8(answer.stdout).ok()
        })
        .collect();
    parse(&listed)
}

/// Reads them off the main thread, now and whenever one of them changes.
pub fn init(handle: &LoopHandle<'static, State>) {
    let (ready, receive) = channel::channel::<Prefs>();
    let inserted = handle.insert_source(receive, |event, (), state| {
        if let channel::Event::Msg(prefs) = event {
            state.take_prefs(prefs);
        }
    });
    if let Err(error) = inserted {
        tracing::warn!(%error, "could not wait for the settings");
        return;
    }
    let (changed, changes) = mpsc::channel::<()>();
    for schema in SCHEMAS {
        watch(schema, changed.clone());
    }
    let reader = thread::Builder::new()
        .name("settings".into())
        .spawn(move || {
            let mut last = None;
            loop {
                let prefs = read();
                if last != Some(prefs) {
                    last = Some(prefs);
                    if ready.send(prefs).is_err() {
                        break;
                    }
                }
                if changes.recv().is_err() {
                    break;
                }
                // Several changes in a row are read once.
                while changes.try_recv().is_ok() {}
            }
        });
    if let Err(error) = reader {
        tracing::warn!(%error, "could not read the settings");
    }
}

/// Says on `changed` each time a key of the schema changes.
fn watch(schema: &str, changed: mpsc::Sender<()>) {
    // `setpriv` has the kernel end the watcher if the engine is stopped without a goodbye.
    let child = Command::new("setpriv")
        .args(["--pdeathsig", "TERM", "--", "gsettings", "monitor", schema])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else {
        tracing::warn!(
            schema,
            "changes to the settings will not be seen until restart"
        );
        return;
    };
    let Some(lines) = child.stdout.take() else {
        return;
    };
    let spawned = thread::Builder::new()
        .name("settings-watch".into())
        .spawn(move || {
            for line in BufReader::new(lines).lines() {
                if line.is_err() || changed.send(()).is_err() {
                    break;
                }
            }
            let _ = child.wait();
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not watch the settings");
    }
}

impl State {
    fn take_prefs(&mut self, prefs: Prefs) {
        self.prefs = prefs;
        for device in &mut self.devices {
            apply(&self.prefs, device);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LISTED: &str = "\
org.gnome.desktop.peripherals.keyboard delay uint32 500
org.gnome.desktop.peripherals.mouse accel-profile 'flat'
org.gnome.desktop.peripherals.mouse left-handed true
org.gnome.desktop.peripherals.mouse natural-scroll false
org.gnome.desktop.peripherals.mouse speed -0.29999999999999999
org.gnome.desktop.peripherals.touchpad click-method 'areas'
org.gnome.desktop.peripherals.touchpad disable-while-typing false
org.gnome.desktop.peripherals.touchpad edge-scrolling-enabled true
org.gnome.desktop.peripherals.touchpad left-handed 'mouse'
org.gnome.desktop.peripherals.touchpad natural-scroll false
org.gnome.desktop.peripherals.touchpad send-events 'disabled-on-external-mouse'
org.gnome.desktop.peripherals.touchpad speed 0.5
org.gnome.desktop.peripherals.touchpad tap-to-click false
org.gnome.desktop.peripherals.touchpad two-finger-scrolling-enabled false
org.gnome.desktop.interface enable-hot-corners true
";

    #[test]
    fn what_was_chosen_is_read() {
        let prefs = parse(LISTED);
        assert!(prefs.hot_corner);
        assert_eq!(
            prefs.mouse,
            Mouse {
                natural: false,
                speed: -0.3,
                flat: Some(true),
                left_handed: true,
            }
        );
        assert_eq!(
            prefs.touchpad,
            Touchpad {
                natural: false,
                speed: 0.5,
                tap: false,
                while_typing_off: false,
                two_finger: false,
                edge: true,
                events: Events::UnlessMouse,
                click: Some(Click::Areas),
                // As the mouse.
                left_handed: true,
            }
        );
    }

    #[test]
    fn with_nothing_to_read_it_works_as_people_expect() {
        let prefs = parse("");
        assert!(!prefs.hot_corner);
        assert!(prefs.touchpad.tap && prefs.touchpad.natural && prefs.touchpad.two_finger);
        assert!(prefs.touchpad.while_typing_off);
        assert!(!prefs.mouse.natural && !prefs.mouse.left_handed);
        assert_eq!(prefs.mouse.flat, None);
        assert_eq!(prefs.touchpad.events, Events::On);
    }

    #[test]
    fn a_speed_out_of_range_or_not_a_number_is_left_alone() {
        for bad in ["7.0", "-2", "nan", "fast"] {
            let line = format!("org.gnome.desktop.peripherals.mouse speed {bad}");
            assert_eq!(parse(&line).mouse.speed, 0.0, "{bad}");
        }
    }
}
