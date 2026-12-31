// SPDX-License-Identifier: GPL-3.0-or-later
//! Now playing. Talk to the current owners, never activate a media player.
//! Pulse streams from games and calls can open the mixer but cannot be paused.
use std::{
    collections::HashMap,
    process::Command,
    sync::mpsc::{self, RecvTimeoutError, SyncSender},
    time::{Duration, Instant},
};
use zbus::{
    blocking::{Connection, connection::Builder, fdo::DBusProxy},
    zvariant::OwnedValue,
};

const ROOT: &str = "org.mpris.MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    Previous,
    Toggle,
    Next,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Source {
    pub owner: String,
    pub name: String,
    pub title: String,
    pub playing: bool,
    pub previous: bool,
    pub toggle: bool,
    pub next: bool,
}

impl Source {
    pub fn allows(&self, action: Transport) -> bool {
        match action {
            Transport::Previous => self.previous,
            Transport::Toggle => self.toggle,
            Transport::Next => self.next,
        }
    }

    pub fn controllable(&self) -> bool {
        self.previous || self.toggle || self.next
    }
}

fn label(value: &str) -> String {
    value
        .trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(96)
        .collect()
}

type Fields = HashMap<String, OwnedValue>;

fn player(owner: String, name: String, mut props: Fields) -> Option<Source> {
    let playing = match <&str>::try_from(props.get("PlaybackStatus")?).ok()? {
        "Playing" => true,
        "Paused" => false,
        _ => return None,
    };
    let title = props
        .remove("Metadata")
        .and_then(|v| Fields::try_from(v).ok())
        .and_then(|mut data| String::try_from(data.remove("xesam:title")?).ok())
        .unwrap_or_default();
    let yes = |key: &str| {
        props
            .get(key)
            .and_then(|v| bool::try_from(v).ok())
            .unwrap_or(false)
    };
    let control = yes("CanControl");
    let toggle = control && yes(if playing { "CanPause" } else { "CanPlay" });
    if !(playing || toggle) {
        return None;
    }
    Some(Source {
        owner,
        name: label(&name),
        title: label(&title),
        playing,
        previous: control && yes("CanGoPrevious"),
        toggle,
        next: control && yes("CanGoNext"),
    })
}

fn players(bus: &Connection, only: Option<&str>) -> zbus::Result<Vec<Source>> {
    let dbus = DBusProxy::new(bus)?;
    let names = dbus.list_names()?;
    let read = |name: &str| -> zbus::Result<Option<Source>> {
        let owner = dbus.get_name_owner(name.try_into()?)?;
        let props: Fields = bus
            .call_method(
                Some(owner.as_str()),
                PATH,
                Some(PROPERTIES),
                "GetAll",
                &(PLAYER,),
            )?
            .body()
            .deserialize()?;
        let identity = bus
            .call_method(
                Some(owner.as_str()),
                PATH,
                Some(PROPERTIES),
                "Get",
                &(ROOT, "Identity"),
            )
            .ok()
            .and_then(|r| r.body().deserialize::<OwnedValue>().ok())
            .and_then(|v| String::try_from(v).ok())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| name.split('.').nth(3).unwrap_or("Audio").to_owned());
        Ok(player(owner.to_string(), identity, props))
    };
    let mut list: Vec<_> = names
        .iter()
        .filter(|name| name.starts_with("org.mpris.MediaPlayer2."))
        .filter(|name| only.is_none_or(|id| matches_player(name.as_str(), id)))
        .filter_map(|name| read(name.as_str()).ok().flatten())
        .collect();
    list.sort_by(|a, b| {
        b.playing
            .cmp(&a.playing)
            .then_with(|| a.owner.cmp(&b.owner))
    });
    list.dedup_by(|a, b| a.owner == b.owner);
    Ok(list)
}

fn matches_player(name: &str, service: &str) -> bool {
    name.strip_prefix("org.mpris.MediaPlayer2.")
        .and_then(|id| id.split('.').next())
        .is_some_and(|part| part.eq_ignore_ascii_case(service))
}

pub type WidgetCommand = (&'static str, String, Transport);
pub type WidgetPlayers = HashMap<&'static str, Source>;

/// Refresh only the installed, pinned media widgets on one worker connection.
/// Never pass a command to another service or a replacement player.
pub fn widget_players(services: Vec<&'static str>, action: Option<WidgetCommand>) -> WidgetPlayers {
    let mut result = WidgetPlayers::new();
    let Ok(bus) =
        Builder::session().and_then(|b| b.method_timeout(Duration::from_millis(650)).build())
    else {
        return result;
    };
    for service in services {
        let current = || players(&bus, Some(service)).ok()?.into_iter().next();
        let Some(mut player) = current() else {
            continue;
        };
        if let Some((id, owner, key)) = &action
            && *id == service
            && *owner == player.owner
            && player.allows(*key)
        {
            if let Err(error) = control(&bus, owner, *key) {
                tracing::warn!(%error,"widget playback control failed");
            }
            let Some(updated) = current() else { continue };
            player = updated;
        }
        result.insert(service, player);
    }
    result
}

fn stream_names(bytes: &[u8]) -> Vec<String> {
    let Ok(streams) = serde_json::from_slice::<Vec<serde_json::Value>>(bytes) else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for stream in streams {
        if stream["corked"] != false || stream["mute"] != false {
            continue;
        }
        let props = &stream["properties"];
        if props["media.role"] == "event" {
            continue;
        }
        if let Some(name) = props["application.name"].as_str().map(label)
            && !name.is_empty()
            && !names.contains(&name)
        {
            names.push(name);
        }
    }
    names
}

fn streams() -> Vec<String> {
    Command::new("pactl")
        .args(["--format=json", "list", "sink-inputs"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| stream_names(&o.stdout))
        .unwrap_or_default()
}

fn merge(mut list: Vec<Source>, streams: &[String]) -> Vec<Source> {
    // MPRIS identities and PipeWire process names need not agree. While
    // anyone is playing, do not duplicate them as a second generic button.
    if !list.iter().any(|p| p.playing) {
        let mut active: Vec<_> = streams
            .iter()
            .map(|name| Source {
                owner: format!("stream:{name}"),
                name: name.clone(),
                playing: true,
                ..Default::default()
            })
            .collect();
        active.append(&mut list);
        active
    } else {
        list
    }
}

pub enum Request {
    Streams,
    Control(String, Transport),
}

fn control(bus: &Connection, owner: &str, action: Transport) -> zbus::Result<()> {
    let method = match action {
        Transport::Previous => "Previous",
        Transport::Toggle => "PlayPause",
        Transport::Next => "Next",
    };
    // Only the unique bus owner shown at the time of the click may receive it.
    if owner.starts_with(':') {
        bus.call_method(Some(owner), PATH, Some(PLAYER), method, &())?;
    }
    Ok(())
}

pub fn follow(tell: impl Fn(Vec<Source>) -> bool + Send + 'static) -> SyncSender<Request> {
    let (send, recv) = mpsc::sync_channel(8);
    std::thread::spawn(move || {
        let mut session = None;
        let mut last = Vec::new();
        let mut inputs = Vec::new();
        let mut scan = Instant::now();
        loop {
            if session.is_none() {
                session = Builder::session()
                    .and_then(|b| b.method_timeout(Duration::from_millis(650)).build())
                    .ok();
            }
            if Instant::now() >= scan {
                inputs = streams();
                scan = Instant::now() + Duration::from_secs(30);
            }
            let sources = match session.as_ref().map(|bus| players(bus, None)) {
                Some(Ok(list)) => list,
                _ => {
                    session = None;
                    Vec::new()
                }
            };
            let next = merge(sources, &inputs);
            if next != last {
                if !tell(next.clone()) {
                    break;
                }
                last = next;
            }
            match recv.recv_timeout(Duration::from_secs(2)) {
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
                Ok(Request::Streams) => {
                    scan = Instant::now();
                    // A burst of stream events represents a single new snapshot.
                    std::thread::sleep(Duration::from_millis(80));
                }
                Ok(Request::Control(owner, action)) => {
                    if let Some(bus) = &session
                        && let Err(error) = control(bus, &owner, action)
                    {
                        tracing::warn!(%error,"playback control failed");
                    }
                }
            }
        }
    });
    send
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::Str;
    #[test]
    fn ignore_muted_paused_event_and_malformed_streams() {
        let bytes=br#"[{"corked":false,"mute":false,"properties":{"application.name":"Game"}},
        {"corked":false,"mute":false,"properties":{"application.name":"Game"}},
        {"corked":true,"mute":false,"properties":{"application.name":"Paused"}},
        {"corked":false,"mute":true,"properties":{"application.name":"Muted"}},
        {"corked":false,"mute":false,"properties":{"application.name":"Click","media.role":"event"}},{}]"#;
        assert_eq!(stream_names(bytes), ["Game"]);
        assert!(stream_names(b"broken").is_empty());
        let paused = Source {
            toggle: true,
            ..Default::default()
        };
        let playing = Source {
            playing: true,
            ..Default::default()
        };
        assert_eq!(merge(vec![paused], &stream_names(bytes))[0].name, "Game");
        assert_eq!(
            merge(vec![playing.clone()], &stream_names(bytes)),
            [playing]
        );
    }
    #[test]
    fn read_nested_metadata_from_a_dbus_dictionary() {
        let fields = Fields::from([
            ("PlaybackStatus".into(), Str::from("Playing").into()),
            (
                "Metadata".into(),
                Fields::from([("xesam:title".into(), Str::from("Horizonte").into())]).into(),
            ),
            ("CanControl".into(), true.into()),
            ("CanPause".into(), true.into()),
        ]);
        let call = zbus::Message::method_call(PATH, "GetAll")
            .unwrap()
            .interface(PROPERTIES)
            .unwrap()
            .build(&(PLAYER,))
            .unwrap();
        let reply = zbus::Message::method_return(&call.header())
            .unwrap()
            .build(&fields)
            .unwrap();
        let loaded: Fields = reply.body().deserialize().unwrap();
        let source = player(":1.2".into(), "Vinilo".into(), loaded).unwrap();
        assert_eq!(source.title, "Horizonte");
        assert!(source.playing && source.toggle);
    }

    #[test]
    fn vinilo_filter_rejects_similar_player_names() {
        let is_vinilo = |name| matches_player(name, "Vinilo");
        assert!(matches_player(
            "org.mpris.MediaPlayer2.vlc.instance42",
            "VLC"
        ));
        assert!(!matches_player("org.mpris.MediaPlayer2.spotify", "VLC"));
        assert!(is_vinilo("org.mpris.MediaPlayer2.Vinilo.instance1"));
        assert!(!is_vinilo("org.mpris.MediaPlayer2.notvinilo"));
        assert!(!is_vinilo("org.mpris.MediaPlayer2.firefox"));
        assert!(!is_vinilo("org.mpris.MediaPlayer2.other.vinilo"));
    }
    #[test]
    fn capabilities_and_state_determine_real_controls() {
        let props = |state: &'static str, can: bool| {
            Fields::from([
                ("PlaybackStatus".into(), Str::from(state).into()),
                ("CanControl".into(), true.into()),
                ("CanPause".into(), can.into()),
                ("CanGoNext".into(), true.into()),
                ("CanPlay".into(), true.into()),
            ])
        };
        let read = |state, can| player(":1.2".into(), "Vinilo".into(), props(state, can));
        assert!(read("Stopped", true).is_none());
        let live = read("Playing", false).unwrap();
        assert!(live.playing && live.next && !live.toggle && !live.previous);
        let paused = read("Paused", false).unwrap();
        assert!(!paused.playing && paused.toggle);
        for key in ["CanControl", "CanPlay"] {
            let mut denied = props("Paused", true);
            denied.insert(key.into(), false.into());
            assert!(player(":1.2".into(), "Vinilo".into(), denied).is_none());
        }
        assert!(player(String::new(), String::new(), Fields::new()).is_none());
        assert_eq!(label(" A\nB "), "AB");
    }
}
