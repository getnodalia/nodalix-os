// SPDX-License-Identifier: GPL-3.0-or-later
//! What the bar shows at a glance: the network, the sound, Bluetooth and silence, and whether a
//! notification has come. Read on a thread of its own, so that a slow answer never holds up
//! the bar.

use std::{
    process::Command,
    sync::mpsc::{self, RecvTimeoutError, Sender},
    time::Duration,
};

use zbus::{
    MatchRule,
    blocking::{Connection, MessageIterator, fdo::DBusProxy},
    message::Type,
    zvariant::OwnedValue,
};

use crate::{battery, bluetooth, wifi};

/// How often it is all looked at when nothing says it has changed.
const EVERY: Duration = Duration::from_secs(5);
/// Changes come in bunches: they are waited out before looking.
const BUNCH: Duration = Duration::from_millis(80);

/// How the computer reaches the network.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Link {
    /// Nothing to tell, as on a computer without NetworkManager.
    #[default]
    Unknown,
    None,
    Wired,
    /// With the strength of the signal, out of 100.
    Wifi(u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// Sampled once on the worker for all outputs, never during a redraw.
    pub battery: Option<(u8, bool)>,
    pub link: Link,
    /// The sound's level out of 100 and whether it is silenced.
    pub volume: Option<(u8, bool)>,
    /// Something is connected over Bluetooth.
    pub bluetooth: bool,
    /// Notifications are not to disturb.
    pub quiet: bool,
    /// When the last notification kept came, in seconds counted from 1970.
    pub newest: i64,
}

/// What `wpctl get-volume` answers, as `Volume: 0.40 [MUTED]`.
pub fn volume(answer: &str) -> Option<(u8, bool)> {
    let level: f32 = answer
        .trim()
        .strip_prefix("Volume:")?
        .split_whitespace()
        .next()?
        .parse()
        .ok()?;
    let level = (level * 100.0).round().clamp(0.0, 255.0) as u8;
    Some((level, answer.contains("[MUTED]")))
}

/// Whether what `pactl subscribe` says is about the sound that is heard. Its other news must be
/// let pass: asking for the level makes a client, which is news, which would ask again.
pub fn about_sound(line: &str) -> bool {
    line.contains(" on sink #") || line.contains(" on server")
}

fn answer(program: &str, arguments: &[&str]) -> Option<String> {
    let output = Command::new(program).args(arguments).output().ok()?;
    String::from_utf8(output.stdout)
        .ok()
        .filter(|_| output.status.success())
}

fn link(bus: &Connection) -> Link {
    const NM: &str = "org.freedesktop.NetworkManager";
    let read = || -> zbus::Result<Link> {
        let answer = bus.call_method(
            Some(NM),
            "/org/freedesktop/NetworkManager",
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &(NM, "PrimaryConnectionType"),
        )?;
        let kind: OwnedValue = answer.body().deserialize()?;
        let kind = String::try_from(kind).unwrap_or_default();
        Ok(match kind.as_str() {
            "" => Link::None,
            "802-11-wireless" => Link::Wifi(wifi::strength(bus)?.unwrap_or_default()),
            _ => Link::Wired,
        })
    };
    read().unwrap_or_default()
}

/// The time of the newest notification the service keeps.
fn newest(bus: &Connection) -> i64 {
    type Past = (u32, String, String, String, i64);
    const SERVICE: &str = "org.freedesktop.Notifications";
    let read = || -> zbus::Result<Vec<Past>> {
        // Asking by name could start another program's notifications, which would keep it.
        if !DBusProxy::new(bus)?.name_has_owner(SERVICE.try_into()?)? {
            return Ok(Vec::new());
        }
        let answer = bus.call_method(
            Some(SERVICE),
            "/os/nodalix/Notifications",
            Some("os.nodalix.Notifications"),
            "History",
            &(),
        )?;
        answer.body().deserialize()
    };
    read()
        .ok()
        .and_then(|past| past.into_iter().map(|past| past.4).max())
        .unwrap_or_default()
}

fn read(system: Option<&Connection>, session: Option<&Connection>) -> Status {
    Status {
        battery: battery::battery(std::path::Path::new(battery::SUPPLIES)),
        link: system.map(link).unwrap_or_default(),
        volume: answer("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"])
            .and_then(|text| volume(&text)),
        bluetooth: bluetooth::list()
            .is_ok_and(|devices| devices.iter().any(|device| device.connected)),
        quiet: answer(
            "gsettings",
            &["get", "org.gnome.desktop.notifications", "show-banners"],
        )
        .is_some_and(|value| value.trim() == "false"),
        newest: session.map(newest).unwrap_or_default(),
    }
}

/// Asks for a look as soon as the notifications say their list has changed.
fn hear(poke: &Sender<()>) -> zbus::Result<()> {
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface("os.nodalix.Notifications")?
        .member("Changed")?
        .build();
    for message in MessageIterator::for_match_rule(rule, &Connection::session()?, None)? {
        message?;
        if poke.send(()).is_err() {
            break;
        }
    }
    Ok(())
}

/// Looks on a thread of its own and hands over what it finds when it differs from the last
/// time. Returns what tells it to look again at once; it ends when `tell` says nobody hears.
pub fn follow(tell: impl Fn(Status) -> bool + Send + 'static) -> Sender<()> {
    let (poke, poked) = mpsc::channel::<()>();
    let heard = poke.clone();
    std::thread::spawn(move || {
        if let Err(error) = hear(&heard) {
            tracing::warn!(%error, "new notifications are only seen at the next look");
        }
    });
    std::thread::spawn(move || {
        let (mut system, mut session) = (None, None);
        let mut last = None;
        loop {
            // A bus that was not there is tried again the next time.
            system = system.or_else(|| Connection::system().ok());
            session = session.or_else(|| Connection::session().ok());
            let now = read(system.as_ref(), session.as_ref());
            if last != Some(now) {
                if !tell(now) {
                    return;
                }
                last = Some(now);
            }
            match poked.recv_timeout(EVERY) {
                Ok(()) => {
                    std::thread::sleep(BUNCH);
                    while poked.try_recv().is_ok() {}
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    });
    poke
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_charge_change_alone_refreshes_the_panel() {
        let empty = Status::default();
        let unplugged = Status {
            battery: Some((73, false)),
            ..empty
        };
        assert_ne!(empty, unplugged);
        assert_ne!(
            unplugged,
            Status {
                battery: Some((73, true)),
                ..unplugged
            }
        );
        assert_ne!(
            unplugged,
            Status {
                battery: Some((72, false)),
                ..unplugged
            }
        );
    }

    #[test]
    fn only_news_of_the_sound_that_is_heard_counts() {
        assert!(about_sound("Event 'change' on sink #47"));
        assert!(about_sound("Event 'change' on server #0"));
        assert!(!about_sound("Event 'new' on client #91"));
        assert!(!about_sound("Event 'change' on sink-input #12"));
    }

    #[test]
    fn the_sound_is_read_from_what_wpctl_says() {
        assert_eq!(volume("Volume: 0.40\n"), Some((40, false)));
        assert_eq!(volume("Volume: 1.00 [MUTED]\n"), Some((100, true)));
        assert_eq!(volume("Volume: 1.50\n"), Some((150, false)));
        assert_eq!(volume(""), None);
        assert_eq!(volume("Translate ID error\n"), None);
    }
}
