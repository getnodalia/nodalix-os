//! Sound: volume, mute and the default device for output and input, through `pactl`, which
//! PipeWire and PulseAudio both answer.

use ajustes_core::audio::{self, Device};
use nodalix_nui::theme::Look;
use nodalix_nui::ui::Ui;

use crate::app::{Cx, Page};
use crate::bg::{Bg, Every, Live};
use crate::cmd::capture;
use crate::gs::{self, Gs};
use crate::i18n::tr;
use crate::kit;

/// Volume changes while a slider moves are sent once it rests.
const DEBOUNCE: f64 = 0.15;
const REFRESH_SECONDS: f64 = 4.0;

#[derive(Clone, Copy)]
enum Kind {
    Output,
    Input,
}

impl Kind {
    fn list(self) -> &'static str {
        match self {
            Kind::Output => "sinks",
            Kind::Input => "sources",
        }
    }
    fn default_name(self) -> &'static str {
        match self {
            Kind::Output => "get-default-sink",
            Kind::Input => "get-default-source",
        }
    }
    fn set_default(self) -> &'static str {
        match self {
            Kind::Output => "set-default-sink",
            Kind::Input => "set-default-source",
        }
    }
    fn set_volume(self) -> &'static str {
        match self {
            Kind::Output => "set-sink-volume",
            Kind::Input => "set-source-volume",
        }
    }
    fn set_mute(self) -> &'static str {
        match self {
            Kind::Output => "set-sink-mute",
            Kind::Input => "set-source-mute",
        }
    }
    fn default_alias(self) -> &'static str {
        match self {
            Kind::Output => "@DEFAULT_SINK@",
            Kind::Input => "@DEFAULT_SOURCE@",
        }
    }
}

/// Runs `pactl` with these arguments, never through a shell, and returns what it printed.
async fn pactl(args: &[&str]) -> Option<String> {
    let mut argv = vec!["pactl"];
    argv.extend_from_slice(args);
    let output = capture(&argv, None).await;
    output.ok.then_some(output.out)
}

/// What `pactl` says about one side.
#[derive(Clone, Default)]
struct Reading {
    devices: Vec<Device>,
    default: String,
}

#[derive(Clone, Default)]
struct State {
    output: Reading,
    input: Reading,
}

async fn read(kind: Kind) -> Reading {
    let devices = pactl(&["-f", "json", "list", kind.list()])
        .await
        .and_then(|json| audio::parse_devices(&json).ok())
        .unwrap_or_default();
    let default = pactl(&[kind.default_name()])
        .await
        .map(|s| s.trim().to_owned())
        .unwrap_or_default();
    Reading { devices, default }
}

async fn look(live: &Live<State>) {
    let output = read(Kind::Output).await;
    let input = read(Kind::Input).await;
    live.set(|s| *s = State { output, input });
}

/// Runs a change and reads again.
fn change(live: &Live<State>, args: Vec<String>) {
    live.run(move |live| async move {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        pactl(&args).await;
        look(&live).await;
    });
}

fn args(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

/// A volume the person is setting, not sent yet.
#[derive(Clone, Copy)]
struct Pending {
    percent: u32,
    since: f64,
    sent: bool,
}

struct Side {
    kind: Kind,
    pending: Option<Pending>,
}

impl Side {
    fn show(
        &mut self,
        ui: &mut Ui,
        look_of: &Look,
        live: &Live<State>,
        reading: &Reading,
        max: f64,
    ) {
        let (title, device_title, mute_title, device_icon, volume_icon) = match self.kind {
            Kind::Output => (
                tr("Output"),
                tr("Output device"),
                tr("Mute"),
                "volume",
                "volume",
            ),
            Kind::Input => (
                tr("Input"),
                tr("Input device"),
                tr("Mute the microphone"),
                "microphone",
                "microphone",
            ),
        };
        let kind = self.kind;
        let current = reading
            .devices
            .iter()
            .position(|d| d.name == reading.default);
        let device = current.and_then(|at| reading.devices.get(at));
        let now = ui.input(|i| i.time);
        // A volume that was sent is what the next reading should say.
        if let Some(pending) = &self.pending {
            if pending.sent && now - pending.since > 2.0 {
                self.pending = None;
            }
        }
        let volume = self
            .pending
            .map(|p| p.percent)
            .or_else(|| device.map(|d| d.volume))
            .unwrap_or(0);
        let names: Vec<&str> = reading
            .devices
            .iter()
            .map(|d| d.description.as_str())
            .collect();
        let pending = &mut self.pending;
        kit::group(ui, look_of, title, "", |rows| {
            rows.row(device_icon, device_title, "", |ui| {
                ui.add_enabled_ui(current.is_some(), |ui| {
                    let picked = kit::pick(
                        ui,
                        look_of,
                        device_title,
                        device_title,
                        &names,
                        current,
                        280.0,
                    );
                    if let Some(chosen) = picked.and_then(|at| reading.devices.get(at)) {
                        change(live, args(&[kind.set_default(), &chosen.name]));
                        *pending = None;
                    }
                });
            });
            rows.row(volume_icon, tr("Volume"), "", |ui| {
                ui.add_enabled_ui(current.is_some(), |ui| {
                    kit::value(ui, look_of, &format!("{volume} %"));
                    let width = (ui.available_width() * 0.62).min(240.0);
                    if let Some(new) =
                        kit::slider(ui, tr("Volume"), f64::from(volume), (0.0, max, 1.0), width)
                    {
                        *pending = Some(Pending {
                            percent: new.round() as u32,
                            since: now,
                            sent: false,
                        });
                    }
                });
            });
            if let Some(on) = kit::switch_row(
                rows,
                "volume-low",
                mute_title,
                "",
                device.is_some_and(|d| d.muted),
                current.is_some(),
            ) {
                change(
                    live,
                    args(&[
                        kind.set_mute(),
                        kind.default_alias(),
                        if on { "1" } else { "0" },
                    ]),
                );
            }
        });
        if let Some(wanted) = &mut self.pending {
            if !wanted.sent {
                if now - wanted.since >= DEBOUNCE {
                    wanted.sent = true;
                    wanted.since = now;
                    change(
                        live,
                        vec![
                            kind.set_volume().to_owned(),
                            kind.default_alias().to_owned(),
                            format!("{}%", wanted.percent),
                        ],
                    );
                } else {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_secs_f64(DEBOUNCE));
                }
            }
        }
    }
}

pub struct Sound {
    state: Live<State>,
    every: Every,
    output: Side,
    input: Side,
    desktop: Option<Gs>,
}

impl Sound {
    pub fn new(bg: &Bg) -> Self {
        Self {
            state: Live::new(bg, State::default()),
            every: Every::default(),
            output: Side {
                kind: Kind::Output,
                pending: None,
            },
            input: Side {
                kind: Kind::Input,
                pending: None,
            },
            desktop: gs::open("org.gnome.desktop.sound"),
        }
    }
}

impl Page for Sound {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look_of = cx.look;
        // Something else may change the volume (the keys, the quick settings).
        if self.every.due(ui.ctx(), REFRESH_SECONDS) {
            self.state.refresh(|live| async move { look(&live).await });
        }
        let state = self.state.get().clone();
        let boost = self
            .desktop
            .as_ref()
            .and_then(|g| g.boolean("allow-volume-above-100-percent"))
            == Some(true);
        let max = if boost { 150.0 } else { 100.0 };
        self.output
            .show(ui, look_of, &self.state, &state.output, max);
        self.input.show(ui, look_of, &self.state, &state.input, max);
        if let Some(g) = &self.desktop {
            gs::group(
                ui,
                look_of,
                tr("Alerts"),
                vec![
                    g.switch("event-sounds", tr("Alert sounds"), ""),
                    g.switch(
                        "allow-volume-above-100-percent",
                        tr("Over-amplification"),
                        tr("Allow a volume above 100%"),
                    ),
                ],
            );
        }
    }
}
