// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the sound can go out and come in, as PipeWire's `wpctl status` tells it.

/// English pactl subscription messages. Queries create client events of their
/// own. Recording streams ("source-output") are not microphone settings either.
pub fn input_changed(line: &str) -> bool {
    line.contains(" on source #") || line.contains(" on server") || line.contains(" on card #")
}

/// A stream notification must not trigger device or microphone queries.
pub fn refresh(line: &str) -> Option<crate::Action> {
    if line.contains(" on sink-input #") {
        Some(crate::Action::RefreshMixer)
    } else if line.contains("'new' on sink #") || line.contains("'remove' on sink #") {
        // Hotplug can also move existing streams. Ignore 'change' here so a
        // drag on the master slider does not repeatedly enumerate devices.
        Some(crate::Action::Look(crate::List::Sound))
    } else {
        input_changed(line).then_some(crate::Action::Look(crate::List::Sound))
    }
}

/// A speaker, a screen with speakers, a microphone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: u32,
    pub name: String,
    pub current: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Devices {
    pub outputs: Vec<Device>,
    pub inputs: Vec<Device>,
}

/// Reads the sinks and sources of the Audio part; Video has lists of the same names.
pub fn devices(status: &str) -> Devices {
    let mut found = Devices::default();
    let mut audio = false;
    let mut list: Option<&mut Vec<Device>> = None;
    for line in status.lines() {
        if !line.starts_with(' ') {
            audio = line.trim() == "Audio";
            list = None;
            continue;
        }
        if !audio {
            continue;
        }
        // The tree's own lines are not part of what it says.
        let said = line.trim_start_matches([' ', '│', '├', '└', '─']);
        match said.trim_end() {
            "Sinks:" => list = Some(&mut found.outputs),
            "Sources:" => list = Some(&mut found.inputs),
            title if title.ends_with(':') => list = None,
            _ => {
                if let Some(list) = list.as_deref_mut()
                    && let Some(device) = device(said)
                {
                    list.push(device);
                }
            }
        }
    }
    found
}

/// A line like "*   47. Name of it   [vol: 0.45]".
fn device(line: &str) -> Option<Device> {
    let current = line.starts_with('*');
    let (id, rest) = line.trim_start_matches('*').trim_start().split_once(". ")?;
    let name = rest.rsplit_once('[').map_or(rest, |(name, _)| name).trim();
    Some(Device {
        id: id.parse().ok()?,
        name: name.to_owned(),
        current,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_source_and_route_changes_refresh_the_microphone() {
        for event in ["change", "new", "remove"] {
            assert!(input_changed(&format!("Event '{event}' on source #48")));
        }
        assert!(input_changed("Event 'change' on server #0"));
        assert!(input_changed("Event 'change' on card #5"));
        for other in ["source-output", "sink", "sink-input", "client", "module"] {
            assert!(!input_changed(&format!("Event 'new' on {other} #47")));
        }
    }

    #[test]
    fn playback_updates_do_not_trigger_input_queries_or_feedback() {
        for event in ["new", "change", "remove"] {
            assert_eq!(
                refresh(&format!("Event '{event}' on sink-input #7")),
                Some(crate::Action::RefreshMixer)
            );
        }
        assert_eq!(
            refresh("Event 'change' on source #10"),
            Some(crate::Action::Look(crate::List::Sound))
        );
        for kind in ["client", "source-output"] {
            assert_eq!(refresh(&format!("Event 'new' on {kind} #7")), None);
        }
    }

    #[test]
    fn hotplug_refreshes_routes_but_master_volume_changes_do_not() {
        for event in ["new", "remove"] {
            assert_eq!(
                refresh(&format!("Event '{event}' on sink #7")),
                Some(crate::Action::Look(crate::List::Sound))
            );
        }
        assert_eq!(refresh("Event 'change' on sink #7"), None);
    }

    const STATUS: &str = "\
PipeWire 'pipewire-0' [1.4.0, a@b, cookie:1]
 └─ Clients:
        31. WirePlumber                          [1.4.0, pid:900]

Audio
 ├─ Devices:
 │      40. Audio interno                        [alsa]
 │\x20\x20
 ├─ Sinks:
 │  *   47. Altavoces                            [vol: 0.45]
 │      52. HDMI / DisplayPort                   [vol: 1.00 MUTED]
 │\x20\x20
 ├─ Sources:
 │  *   48. Micrófono interno                    [vol: 1.00]
 │\x20\x20
 ├─ Filters:
 │\x20\x20
 └─ Streams:
        70. Firefox
             71. output_FL       > Altavoces:playback_FL\t[active]

Video
 ├─ Devices:
 │      60. Cámara                               [v4l2]
 │\x20\x20
 ├─ Sinks:
 │\x20\x20
 ├─ Sources:
 │  *   61. Cámara (V4L2)
 │\x20\x20
 └─ Streams:
";

    #[test]
    fn the_outputs_and_inputs_of_sound_are_read_and_not_those_of_video() {
        let device = |id, name: &str, current| Device {
            id,
            name: name.into(),
            current,
        };
        assert_eq!(
            devices(STATUS),
            Devices {
                outputs: vec![
                    device(47, "Altavoces", true),
                    device(52, "HDMI / DisplayPort", false),
                ],
                inputs: vec![device(48, "Micrófono interno", true)],
            }
        );
        assert_eq!(devices(""), Devices::default());
    }
}
