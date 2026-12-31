// SPDX-License-Identifier: GPL-3.0-or-later
//! One row per application. Target only the playback streams seen at paint time.
//! PipeWire's Pulse server may reuse stream indices after a client exits.
use serde_json::Value;
use std::collections::BTreeMap;

const NORMAL: u64 = 65_536;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Stream {
    index: u32,
    client: u32,
    serial: Option<u64>,
    pid: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    identity: (String, String),
    streams: Vec<Stream>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    pub target: Target,
    pub name: String,
    pub percent: u8,
    pub muted: bool,
    // Output per stream, independent of the identity used by volume gestures.
    destinations: BTreeMap<u32, Option<u32>>,
}

impl App {
    // Tie pointer capture to a stream even when the list is re-ordered.
    pub fn first(&self) -> Stream {
        self.target.streams[0]
    }

    pub fn route<'a>(&self, outputs: &'a [Sink]) -> Option<Route<'a>> {
        let mut current = None;
        for id in self.destinations.values() {
            let id = (*id)?;
            let sink = outputs.iter().find(|s| s.index == id)?;
            current = Some(match current {
                None => Route::One(sink),
                Some(Route::One(other)) if other == sink => Route::One(sink),
                _ => Route::Mixed,
            });
        }
        current
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route<'a> {
    One(&'a Sink),
    Mixed,
}

/// Pulse indices are independent of the PipeWire node IDs used by wpctl.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sink {
    pub index: u32,
    pub label: String,
    name: String,
    serial: Option<u64>,
}

fn caption(name: &str) -> String {
    name.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(72)
        .collect()
}

fn index(value: &Value) -> Option<u32> {
    let id = u32::try_from(number(value)?).ok()?;
    (id != u32::MAX).then_some(id)
}

pub fn sinks(json: &str) -> Vec<Sink> {
    let Ok(items) = serde_json::from_str::<Vec<Value>>(json) else {
        return Vec::new();
    };
    let mut found = BTreeMap::new();
    let mut counts = BTreeMap::new();
    for item in items {
        let (Some(index), Some(name)) = (index(&item["index"]), item["name"].as_str()) else {
            continue;
        };
        if name.trim().is_empty() {
            continue;
        }
        let label = item["description"]
            .as_str()
            .map(caption)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| caption(name));
        if label.is_empty() {
            continue;
        }
        *counts.entry(label.clone()).or_insert(0) += 1;
        let sink = Sink {
            index,
            name: name.into(),
            label,
            serial: number(&item["properties"]["object.serial"]),
        };
        if found.insert(index, sink).is_some() {
            // No safe choice when a snapshot assigns two devices the same id.
            return Vec::new();
        }
    }
    found
        .into_values()
        .map(|mut sink| {
            if counts[&sink.label] > 1 {
                sink.label = format!("#{} · {}", sink.index, sink.label);
            }
            sink
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Volume(u8),
    Mute(bool),
}

fn number(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

fn key(input: &Value) -> Option<Stream> {
    let props = &input["properties"];
    Some(Stream {
        index: index(&input["index"])?,
        client: index(&input["client"])?,
        serial: number(&props["object.serial"]),
        pid: number(&props["application.process.id"]).and_then(|n| n.try_into().ok()),
    })
}

fn channels(input: &Value) -> Option<Vec<u64>> {
    let volume = input["volume"].as_object()?;
    if volume.is_empty() || input["volume_writable"] == false {
        return None;
    }
    let level = |v: &Value| v["value"].as_u64().filter(|n| *n <= u32::MAX as u64);
    // JSON object keys do not preserve the server's channel order.
    if let Some(map) = input["channel_map"].as_str() {
        let values: Vec<_> = map
            .split(',')
            .map(|c| level(volume.get(c.trim())?))
            .collect::<Option<_>>()?;
        return (values.len() == volume.len()).then_some(values);
    }
    let first = level(volume.values().next()?)?;
    volume
        .values()
        .all(|v| level(v) == Some(first))
        .then_some(vec![first])
}

#[derive(Default)]
pub struct Mixer {
    pub apps: Vec<App>,
    levels: BTreeMap<Stream, Vec<u64>>,
}

pub fn parse(json: &str) -> Mixer {
    let Ok(inputs) = serde_json::from_str::<Vec<Value>>(json) else {
        return Mixer::default();
    };
    let mut groups = BTreeMap::new();
    let mut levels = BTreeMap::new();
    for input in inputs {
        let props = &input["properties"];
        if props["media.role"] == "event" {
            continue;
        }
        let (Some(stream), Some(muted), Some(values), Some(name)) = (
            key(&input),
            input["mute"].as_bool(),
            channels(&input),
            props["application.name"].as_str(),
        ) else {
            continue;
        };
        let clean = caption(name);
        if clean.is_empty() || levels.contains_key(&stream) {
            continue;
        }
        // Never group unrelated clients just because their display names agree.
        let id = props["application.id"].as_str().unwrap_or_default();
        let binary = props["application.process.binary"]
            .as_str()
            .unwrap_or_default();
        let identity = if id.is_empty() && binary.is_empty() {
            (format!("client:{}", stream.client), name.to_owned())
        } else {
            (format!("app:{id}"), binary.to_owned())
        };
        let app = groups.entry(identity.clone()).or_insert_with(|| App {
            target: Target {
                identity,
                streams: Vec::new(),
            },
            name: clean,
            percent: 0,
            muted: true,
            destinations: BTreeMap::new(),
        });
        let peak = values.iter().copied().max().unwrap_or(0);
        let percent = ((peak * 100 + NORMAL / 2) / NORMAL).min(100) as u8;
        app.percent = app.percent.max(percent);
        app.muted &= muted;
        app.target.streams.push(stream);
        app.destinations.insert(stream.index, index(&input["sink"]));
        levels.insert(stream, values);
    }
    let mut apps: Vec<App> = groups.into_values().collect();
    for app in &mut apps {
        app.target.streams.sort_unstable();
    }
    apps.sort_by_cached_key(|app| app.name.to_lowercase());
    Mixer { apps, levels }
}

impl Mixer {
    /// Validate both ends of a move on fresh snapshots. Only send indices to
    /// pactl. Moving a stream that's already on the right sink can fail.
    pub fn move_to(
        &self,
        target: &Target,
        output: &Sink,
        available: &[Sink],
        mut run: impl FnMut(&[String]) -> bool,
    ) -> bool {
        let Some(app) = self.apps.iter().find(|app| &app.target == target) else {
            return false;
        };
        if !available.contains(output) || app.route(available).is_none() {
            return false;
        }
        app.destinations.iter().all(|(stream, current)| {
            *current == Some(output.index)
                || run(&[
                    "move-sink-input".into(),
                    stream.to_string(),
                    output.index.to_string(),
                ])
        })
    }

    /// Check a fresh snapshot in the worker. If a stream was replaced,
    /// refresh the list without applying an old gesture to the new client.
    pub fn apply(
        &self,
        target: &Target,
        change: Change,
        mut run: impl FnMut(&[String]) -> bool,
    ) -> bool {
        if !self.apps.iter().any(|a| &a.target == target) {
            return false;
        }
        target.streams.iter().all(|stream| {
            let index = stream.index.to_string();
            match change {
                Change::Mute(mute) => run(&[
                    "set-sink-input-mute".into(),
                    index,
                    u8::from(mute).to_string(),
                ]),
                Change::Volume(percent) => {
                    let Some(levels) = self.levels.get(stream) else {
                        return false;
                    };
                    let peak = levels.iter().copied().max().unwrap_or(0);
                    let value = (u64::from(percent.min(100)) * NORMAL + 50) / 100;
                    let mut args = vec!["set-sink-input-volume".into(), index];
                    // Preserve the channel balance and the independent mute flag.
                    for level in levels {
                        let scaled = (level * value + peak / 2)
                            .checked_div(peak)
                            .unwrap_or(value);
                        args.push(scaled.to_string());
                    }
                    run(&args)
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::{Action, News, Status, queue};
    use serde_json::json;

    fn input(index: u32, client: u32, id: &str) -> Value {
        json!({
            "index": index, "client": client.to_string(), "mute": false,
            "channel_map": "front-right,front-left",
            "volume": { "front-left": {"value": 16384}, "front-right": {"value": 32768} },
            "properties": {"application.name": " Vi\nnilo ", "application.id": id, "object.serial": "724"}
        })
    }

    fn snapshot(inputs: &[Value]) -> Mixer {
        parse(&serde_json::to_string(inputs).unwrap())
    }

    fn devices() -> Vec<Sink> {
        sinks(
            r#"[
            {"index":"8","name":"bt","description":"Auriculares","properties":{"object.serial":"110"}},
            {"index":0,"name":"analog","description":"Altavoces"}
        ]"#,
        )
    }

    fn playing(id: u32, sink: u32) -> Value {
        let mut stream = input(id, 12, "player");
        stream["sink"] = sink.into();
        stream
    }

    #[test]
    fn sink_labels_are_distinguishable_and_malformed_indices_are_not_targets() {
        let outputs = sinks(
            r#"[
            {"index":"0","name":"a","description":" US\nB "},
            {"index":2,"name":"b","description":"USB"},
            {"index":5,"name":"HDMI","description":""},
            {"index":4294967295,"name":"absent"},
            {"index":-1,"name":"invalid"},
            {"index":8,"name":""}
        ]"#,
        );
        assert_eq!(
            outputs.iter().map(|s| s.label.as_str()).collect::<Vec<_>>(),
            ["#0 · USB", "#2 · USB", "HDMI"]
        );
        assert!(sinks(r#"[{"index":1,"name":"a"},{"index":1,"name":"b"}]"#).is_empty());
        assert!(sinks("unavailable").is_empty());
    }

    #[test]
    fn only_move_the_selected_apps_streams_that_need_to_change_output() {
        let outputs = devices();
        let mut already_there = playing(20, 8);
        already_there["sink"] = "8".into();
        let mut other = input(7, 42, "call");
        other["sink"] = 0.into();
        let data = snapshot(&[playing(12, 0), other, already_there, playing(2, 0)]);
        let app = &data.apps[1];
        assert_eq!(app.route(&outputs), Some(Route::Mixed));
        let mut calls = Vec::new();
        assert!(data.move_to(&app.target, &outputs[1], &outputs, |args| {
            calls.push(args.join(" "));
            true
        }));
        assert_eq!(calls, ["move-sink-input 2 8", "move-sink-input 12 8"]);
        let moved = snapshot(&[playing(12, 8), playing(20, 8), playing(2, 8)]);
        assert_eq!(moved.apps[0].route(&outputs), Some(Route::One(&outputs[1])));
        assert!(
            moved.move_to(&app.target, &outputs[1], &outputs, |_| panic!(
                "already there"
            ))
        );
    }

    #[test]
    fn missing_routes_do_not_disable_volume_or_partially_move_a_group() {
        let outputs = devices();
        for missing in [json!(null), json!("N/A"), json!(42), json!(-1)] {
            let mut unknown = playing(7, 0);
            unknown["sink"] = missing;
            let data = snapshot(&[playing(1, 0), playing(2, 8), unknown]);
            let app = &data.apps[0];
            assert_eq!(app.route(&outputs), None);
            assert!(
                !data.move_to(&app.target, &outputs[1], &outputs, |_| panic!(
                    "partial move"
                ))
            );
            assert!(data.apply(&app.target, Change::Volume(32), |_| true));
        }
    }

    #[test]
    fn unplug_reused_ids_and_stream_rollover_are_checked_before_a_move() {
        let outputs = devices();
        let data = snapshot(&[playing(1, 0), playing(2, 0)]);
        let target = &data.apps[0].target;
        let mut recycled = outputs.clone();
        recycled[1].serial = Some(111);
        let mut renamed = outputs.clone();
        renamed[1].name = "hdmi".into();
        for now in [&outputs[..1], &recycled, &renamed] {
            assert!(!data.move_to(target, &outputs[1], now, |_| panic!("stale output")));
        }
        let mut stream = playing(2, 0);
        stream["properties"]["object.serial"] = 725.into();
        let fresh = snapshot(&[playing(1, 0), stream]);
        assert!(!fresh.move_to(target, &outputs[1], &outputs, |_| panic!("stale stream")));
        let mut attempted = 0;
        assert!(!data.move_to(target, &outputs[1], &outputs, |_| {
            attempted += 1;
            false
        }));
        assert_eq!(attempted, 1);
    }

    #[test]
    fn routing_separates_drags_and_only_confirmed_destinations_are_displayed() {
        let outputs = devices();
        let apps = snapshot(&[playing(1, 0)]).apps;
        let target = &apps[0].target;
        let move_app = Action::Route(target.clone(), outputs[1].clone());
        let drag = |level| Action::Mix(target.clone(), Change::Volume(level));
        let mut waiting = Vec::new();
        for action in [drag(20), drag(35), move_app.clone(), drag(45), drag(30)] {
            queue(&mut waiting, action);
        }
        assert_eq!(waiting, [drag(35), move_app.clone(), drag(30)]);
        let mut status = Status {
            playback: apps.clone(),
            volume: Some((0.7, false)),
            microphone: Some((0.4, true)),
            ..Status::default()
        };
        status.hear(News::Mixer(0, apps.clone(), outputs.clone(), false));
        status.take(&move_app);
        status.hear(News::Mixer(0, vec![], vec![], true));
        assert!(!status.mixer_failed);
        assert_eq!(
            status.playback[0].route(&status.sinks),
            Some(Route::One(&outputs[0]))
        );
        status.hear(News::Mixer(
            1,
            snapshot(&[playing(1, 8)]).apps,
            outputs.clone(),
            false,
        ));
        assert_eq!(
            status.playback[0].route(&status.sinks),
            Some(Route::One(&outputs[1]))
        );
        assert_eq!(status.volume, Some((0.7, false)));
        assert_eq!(status.microphone, Some((0.4, true)));
        assert!(crate::system::command(&move_app, None).is_none());
    }

    #[test]
    fn streams_are_grouped_by_application_and_not_by_caption() {
        let mut paused = input(21, 7, "player");
        paused["corked"] = true.into();
        paused["mute"] = true.into();
        let data = snapshot(&[paused, input(11, 6, "player"), input(9, 8, "chat")]);
        assert_eq!(data.apps.len(), 2);
        let app = &data.apps[1];
        assert_eq!(
            (app.name.as_str(), app.percent, app.muted),
            ("Vinilo", 50, false)
        );
        let mut calls = Vec::new();
        assert!(data.apply(&app.target, Change::Mute(true), |args| {
            calls.push(args.join(" "));
            true
        }));
        assert_eq!(
            calls,
            ["set-sink-input-mute 11 1", "set-sink-input-mute 21 1"]
        );
        let fallback = snapshot(&[input(4, 6, ""), input(5, 7, "")]);
        assert_eq!(fallback.apps.len(), 2);
    }

    #[test]
    fn channel_order_balance_and_mute_survive_a_volume_drag() {
        let mut stream = input(7, 42, "org.test");
        stream["mute"] = true.into();
        let data = snapshot(&[stream]);
        let app = &data.apps[0];
        assert!(app.muted);
        for (requested, right, left) in [(25, 16384, 8192), (0, 0, 0), (150, 65536, 32768)] {
            let mut calls = Vec::new();
            assert!(data.apply(&app.target, Change::Volume(requested), |args| {
                calls.push(args.join(" "));
                true
            }));
            assert_eq!(calls, [format!("set-sink-input-volume 7 {right} {left}")]);
        }
    }

    #[test]
    fn raising_a_zero_level_sets_all_channels_without_unmuting() {
        let mut stream = input(7, 42, "org.test");
        stream["mute"] = true.into();
        stream["volume"] = json!({"front-left":{"value":0},"front-right":{"value":0}});
        let data = snapshot(&[stream]);
        let mut calls = vec![];
        assert!(
            data.apply(&data.apps[0].target, Change::Volume(50), |args| {
                calls.push(args.join(" "));
                true
            })
        );
        assert_eq!(calls, ["set-sink-input-volume 7 32768 32768"]);
    }

    #[test]
    fn invalid_or_event_streams_never_receive_controls() {
        assert!(parse("invalid").apps.is_empty());
        for (field, bad) in [
            ("index", json!(-1)),
            ("client", json!("N/A")),
            ("volume", json!({})),
            ("volume_writable", json!(false)),
            ("channel_map", json!("mono,unknown")),
            (
                "properties",
                json!({"application.name":"click","media.role":"event"}),
            ),
        ] {
            let mut stream = input(5, 4, "test");
            stream[field] = bad;
            assert!(snapshot(&[stream]).apps.is_empty(), "{field}");
        }
    }

    #[test]
    fn never_redirect_a_gesture_if_a_stream_disappears_or_is_replaced() {
        let a = input(8, 41, "player");
        let b = input(9, 41, "player");
        let data = snapshot(&[a.clone(), b.clone()]);
        let target = &data.apps[0].target;
        let mut recycled = b;
        recycled["properties"]["object.serial"] = "725".into();
        for other in [
            vec![a.clone()],
            vec![a.clone(), recycled],
            vec![a.clone(), input(9, 42, "player")],
            vec![a, input(9, 41, "different")],
        ] {
            assert!(
                !snapshot(&other).apply(target, Change::Mute(true), |_| panic!("unexpected write"))
            );
        }
        let mut calls = 0;
        assert!(!data.apply(target, Change::Mute(false), |_| {
            calls += 1;
            false
        }));
        assert_eq!(calls, 1);
    }

    #[test]
    fn coalesce_each_drag_separately_and_ignore_outdated_readback() {
        let apps = snapshot(&[input(5, 2, "a"), input(6, 3, "b")]).apps;
        let mix = |i: usize, level| Action::Mix(apps[i].target.clone(), Change::Volume(level));
        let mute = Action::Mix(apps[0].target.clone(), Change::Mute(true));
        let mut waiting = Vec::new();
        for action in [mix(0, 20), mix(1, 35), mix(0, 40), mute.clone(), mix(0, 90)] {
            queue(&mut waiting, action);
        }
        assert_eq!(waiting, [mix(0, 40), mix(1, 35), mute, mix(0, 90)]);
        let mut status = Status {
            playback: apps.clone(),
            volume: Some((0.7, false)),
            microphone: Some((0.4, true)),
            ..Status::default()
        };
        status.take(&mix(0, 20));
        status.hear(News::Mixer(0, apps.clone(), vec![], false));
        assert_eq!(status.playback[0].percent, 20);
        assert_eq!(status.playback[1].percent, 50);
        status.hear(News::Mixer(1, apps, vec![], true));
        assert_eq!(status.playback[0].percent, 50);
        assert!(status.mixer_failed);
        assert_eq!(status.volume, Some((0.7, false)));
        assert_eq!(status.microphone, Some((0.4, true)));
    }
}
