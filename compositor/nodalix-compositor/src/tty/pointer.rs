// SPDX-License-Identifier: GPL-3.0-or-later
//! Mirror Settings without polling or running commands on the input thread.
use smithay::reexports::{
    calloop::channel::Sender,
    input::{AccelProfile, Device},
};
use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    thread,
};

const MOUSE: &str = "org.gnome.desktop.peripherals.mouse";
const TOUCH: &str = "org.gnome.desktop.peripherals.touchpad";

#[derive(Clone, Copy, Debug, Default)]
pub struct Preferences {
    touch: bool,
    speed: Option<f64>,
    profile: Option<AccelProfile>,
    reset: bool,
}

fn speed(text: &str) -> Option<f64> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|n| (-1.0..=1.0).contains(n))
}

impl Preferences {
    fn read(schema: &str) -> Self {
        let get = |key| crate::wallpaper::setting(schema, key);
        let name = get("accel-profile");
        Self {
            touch: schema == TOUCH,
            speed: get("speed").and_then(|v| speed(&v)),
            profile: match name.as_deref() {
                Some("flat") => Some(AccelProfile::Flat),
                Some("adaptive") => Some(AccelProfile::Adaptive),
                _ => None,
            },
            reset: name.as_deref() == Some("default"),
        }
    }

    pub fn apply(&self, device: &mut Device) {
        if (device.config_tap_finger_count() > 0) != self.touch
            || !device.config_accel_is_available()
        {
            return;
        }
        let profile = if self.reset {
            device.config_accel_default_profile()
        } else {
            self.profile
        };
        if let Some(profile) = profile
            && device.config_accel_profiles().contains(&profile)
            && let Err(error) = device.config_accel_set_profile(profile)
        {
            tracing::debug!(?error, "pointer profile unavailable");
        }
        if let Some(speed) = self.speed
            && let Err(error) = device.config_accel_set_speed(speed)
        {
            tracing::debug!(?error, "pointer speed unavailable");
        }
    }

    pub fn index(&self) -> usize {
        usize::from(self.touch)
    }
}

#[derive(Default)]
pub struct Watch(Vec<Child>);
impl Drop for Watch {
    fn drop(&mut self) {
        for child in &mut self.0 {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

pub enum Update {
    Device(Preferences),
    Size(u32),
    Theme(String),
}

pub fn follow(sender: Sender<Update>) -> Watch {
    let mut watch = Watch::default();
    for schema in [MOUSE, TOUCH, "org.gnome.desktop.interface"] {
        let mut child = Command::new("setpriv")
            .args(["--pdeathsig", "TERM", "--", "gsettings", "monitor", schema])
            .stdout(Stdio::piped())
            .spawn()
            .ok();
        let stdout = child.as_mut().and_then(|c| c.stdout.take());
        watch.0.extend(child);
        let reply = sender.clone();
        thread::spawn(move || {
            let interface = schema == "org.gnome.desktop.interface";
            if !interface
                && reply
                    .send(Update::Device(Preferences::read(schema)))
                    .is_err()
            {
                return;
            }
            if let Some(stdout) = stdout {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    let update = if interface {
                        if let Some(size) = line
                            .strip_prefix("cursor-size:")
                            .and_then(crate::cursor::valid_size)
                        {
                            Update::Size(size)
                        } else if line.starts_with("cursor-theme:") {
                            let Some(theme) = crate::wallpaper::setting(schema, "cursor-theme")
                            else {
                                continue;
                            };
                            Update::Theme(theme)
                        } else {
                            continue;
                        }
                    } else if line.starts_with("speed:") || line.starts_with("accel-profile:") {
                        Update::Device(Preferences::read(schema))
                    } else {
                        continue;
                    };
                    if reply.send(update).is_err() {
                        break;
                    }
                }
            }
        });
    }
    watch
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_valid_libinput_values_are_applied() {
        for value in ["-1", "0", "0.35", "1"] {
            assert_eq!(speed(value), value.parse().ok());
        }
        for value in ["NaN", "inf", "-1.1", "1.1", "fast"] {
            assert_eq!(speed(value), None);
        }
    }
}
