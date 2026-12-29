// SPDX-License-Identifier: GPL-3.0-or-later
//! What the bar shows at a glance: the network, the sound, Bluetooth and silence, and whether a
//! notification has come. Read on a thread of its own, so that a slow answer never holds up
//! the bar.

use std::{
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
        mpsc::{self, RecvTimeoutError, SyncSender, TrySendError},
    },
    time::{Duration, Instant},
};

use zbus::{
    MatchRule,
    blocking::{Connection, MessageIterator, fdo::DBusProxy},
    message::Type,
    zvariant::OwnedValue,
};

use crate::{battery, bluetooth, wifi};

/// Health check for the network, battery and sources without a live monitor.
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

/// Ask the current owner directly, without activating a notification service.
/// Only older Nodalix sessions lack the timestamp method.
fn newest(bus: &Connection) -> i64 {
    type Past = (u32, String, String, String, i64);
    let read = || -> zbus::Result<i64> {
        let owner =
            DBusProxy::new(bus)?.get_name_owner("org.freedesktop.Notifications".try_into()?)?;
        let call = |member: &'static str| {
            bus.call_method(
                Some(owner.as_str()),
                "/os/nodalix/Notifications",
                Some("os.nodalix.Notifications"),
                member,
                &(),
            )
        };
        match call("Newest") {
            Ok(answer) => answer.body().deserialize(),
            Err(zbus::Error::MethodError(name, _, _))
                if name.as_str() == "org.freedesktop.DBus.Error.UnknownMethod" =>
            {
                let past: Vec<Past> = call("History")?.body().deserialize()?;
                Ok(past.iter().map(|past| past.4).max().unwrap_or_default())
            }
            Err(error) => Err(error),
        }
    };
    read().unwrap_or_default()
}

const SOUND: u8 = 1;
const QUIET: u8 = 2;
const NEWS: u8 = 4;
const DEVICES: u8 = 8;
const STOP: u8 = 16;
const ALL: u8 = SOUND | QUIET | NEWS | DEVICES;
const RECHECK: Duration = Duration::from_secs(60);

/// Periodic work has its own deadlines even during continuous slider input.
struct Schedule {
    next: Instant,
    full: Instant,
}

impl Schedule {
    fn new(now: Instant) -> Self {
        Self {
            next: now,
            full: now,
        }
    }

    fn due(&mut self, now: Instant, watched: u8, mut dirty: u8) -> u8 {
        if now >= self.next {
            dirty |= DEVICES | NEWS | ((SOUND | QUIET) & !watched);
            self.next = now + EVERY;
        }
        if now >= self.full {
            dirty |= ALL;
            self.full = now + RECHECK;
            self.next = now + EVERY;
        }
        dirty
    }

    fn wait(&self, now: Instant) -> Duration {
        self.next.min(self.full).saturating_duration_since(now)
    }
}

/// A single wakeup and one bit per source, even if an external program stalls.
#[derive(Clone)]
struct Pending {
    changes: Arc<AtomicU8>,
    watched: Arc<AtomicU8>,
    sender: SyncSender<()>,
}

impl Pending {
    fn channel() -> (Self, mpsc::Receiver<()>) {
        let (sender, receiver) = mpsc::sync_channel(1);
        (
            Self {
                changes: Arc::default(),
                watched: Arc::default(),
                sender,
            },
            receiver,
        )
    }

    fn mark(&self, source: u8) -> bool {
        self.changes.fetch_or(source, Ordering::Release);
        !matches!(
            self.sender.try_send(()),
            Err(TrySendError::Disconnected(()))
        )
    }

    fn take(&self) -> u8 {
        self.changes.swap(0, Ordering::AcqRel)
    }
}

/// Sources whose command-line monitors can end independently.
#[derive(Clone, Copy)]
pub enum Source {
    Sound,
    Quiet,
}

impl Source {
    fn bit(self) -> u8 {
        match self {
            Self::Sound => SOUND,
            Self::Quiet => QUIET,
        }
    }
}

pub struct Follow(Pending);

impl Follow {
    pub fn monitoring(&self, source: Source, enabled: bool) {
        if enabled {
            self.0.watched.fetch_or(source.bit(), Ordering::Release);
        } else {
            self.0.watched.fetch_and(!source.bit(), Ordering::Release);
            self.changed(source);
        }
    }

    pub fn changed(&self, source: Source) {
        self.0.mark(source.bit());
    }
}

impl Drop for Follow {
    fn drop(&mut self) {
        self.0.mark(STOP);
    }
}

#[derive(Default)]
struct Reader {
    system: Option<Connection>,
    session: Option<Connection>,
    status: Status,
}

impl Reader {
    fn update(&mut self, dirty: u8) -> Status {
        if dirty & DEVICES != 0 {
            self.status.battery = battery::battery(std::path::Path::new(battery::SUPPLIES));
            if self.system.is_none() {
                self.system = Connection::system().ok();
            }
            self.status.link = self.system.as_ref().map(link).unwrap_or_default();
            self.status.bluetooth = self.system.as_ref().is_some_and(bluetooth::connected);
        }
        if dirty & NEWS != 0 {
            if self.session.is_none() {
                self.session = Connection::session().ok();
            }
            self.status.newest = self.session.as_ref().map(newest).unwrap_or_default();
        }
        if dirty & SOUND != 0 {
            self.status.volume = answer("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"])
                .and_then(|text| volume(&text));
        }
        if dirty & QUIET != 0 {
            self.status.quiet = answer(
                "gsettings",
                &["get", "org.gnome.desktop.notifications", "show-banners"],
            )
            .is_some_and(|value| value.trim() == "false");
        }
        self.status
    }
}

/// Asks for a look as soon as the notifications say their list has changed.
fn hear(poke: &Pending) -> zbus::Result<()> {
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface("os.nodalix.Notifications")?
        .member("Changed")?
        .build();
    for message in MessageIterator::for_match_rule(rule, &Connection::session()?, None)? {
        message?;
        if !poke.mark(NEWS) {
            break;
        }
    }
    Ok(())
}

/// Read only the changed sources on a worker, then publish a single snapshot.
pub fn follow(tell: impl Fn(Status) -> bool + Send + 'static) -> Follow {
    let (pending, receiver) = Pending::channel();
    let heard = pending.clone();
    std::thread::spawn(move || {
        if let Err(error) = hear(&heard) {
            tracing::warn!(%error, "new notifications are only seen at the next look");
        }
    });
    let worker = pending.clone();
    std::thread::spawn(move || {
        let mut reader = Reader::default();
        let mut schedule = Schedule::new(Instant::now());
        let mut last = None;
        loop {
            let changes = worker.take();
            if changes & STOP != 0 {
                return;
            }
            let dirty = schedule.due(
                Instant::now(),
                worker.watched.load(Ordering::Acquire),
                changes,
            );
            if dirty != 0 {
                let now = reader.update(dirty);
                if last != Some(now) {
                    if !tell(now) {
                        return;
                    }
                    last = Some(now);
                }
            }
            match receiver.recv_timeout(schedule.wait(Instant::now())) {
                Ok(()) => std::thread::sleep(BUNCH.min(schedule.wait(Instant::now()))),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    });
    Follow(pending)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_monitors_and_fallback_have_independent_deadlines() {
        let start = Instant::now();
        for (watched, expected) in [
            (0, (121, 121)),
            (SOUND, (11, 121)),
            (SOUND | QUIET, (11, 11)),
        ] {
            let mut schedule = Schedule::new(start);
            let mut calls = (0, 0);
            let mut devices = 0;
            for second in 0..=600 {
                let dirty = schedule.due(start + Duration::from_secs(second), watched, 0);
                calls.0 += i32::from(dirty & SOUND != 0);
                calls.1 += i32::from(dirty & QUIET != 0);
                devices += i32::from(dirty & DEVICES != 0);
            }
            assert_eq!(calls, expected);
            assert_eq!(devices, 121);
        }
    }

    #[test]
    fn sliding_the_volume_never_starves_the_battery_or_reads_quiet() {
        let start = Instant::now();
        let mut schedule = Schedule::new(start);
        assert_eq!(schedule.due(start, SOUND | QUIET, 0), ALL);
        for n in 1..=100 {
            let dirty = schedule.due(start + Duration::from_millis(n * 100), SOUND | QUIET, SOUND);
            assert_eq!(
                dirty,
                if n % 50 == 0 {
                    SOUND | DEVICES | NEWS
                } else {
                    SOUND
                }
            );
        }
        assert_eq!(
            schedule.due(start + Duration::from_secs(11), SOUND | QUIET, NEWS),
            NEWS
        );
    }

    #[test]
    fn repeated_events_share_one_wakeup_and_recover_after_a_monitor_stops() {
        let (pending, rx) = Pending::channel();
        let follow = Follow(pending.clone());
        follow.monitoring(Source::Sound, true);
        follow.monitoring(Source::Quiet, true);
        for _ in 0..10_000 {
            follow.changed(Source::Sound);
        }
        pending.mark(NEWS);
        follow.monitoring(Source::Quiet, false);
        assert_eq!(rx.try_iter().count(), 1);
        assert_eq!(pending.take(), SOUND | QUIET | NEWS);
        assert_eq!(pending.watched.load(Ordering::Acquire), SOUND);
        assert_eq!(pending.take(), 0);
        drop(follow);
        assert_eq!(pending.take(), STOP);
        drop(rx);
        assert!(!pending.mark(NEWS));
    }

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
