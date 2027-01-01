// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodalix's quick settings: sound, light, networks, Bluetooth, battery, power. It opens over
//! the windows like the application view, does what is asked and leaves.

mod mixer;
mod mosaic;
mod sound;
mod system;
mod view;

use std::{
    path::Path,
    process::Command,
    sync::mpsc,
    thread::{self, JoinHandle},
    time::Duration,
};

use nodalia_theme::{Mode, Palette};
use nodalix_shell::{
    battery, devices,
    host::{self, App, Surface},
    theme,
    toolkit::{
        reexports::{
            calloop::{
                LoopHandle,
                channel::{Channel, Event, Sender, channel},
            },
            client::protocol::wl_seat,
        },
        shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer},
    },
    watch,
};

use crate::{
    system::{Action, List, News, Power, Revision, Status, bluetooth, wifi},
    view::{Outcome, View},
};

type Host = host::Host<Quick>;

struct Quick {
    mosaic: mosaic::Mosaic,
    status: Status,
    view: View,
    doer: mpsc::Sender<(Action, Revision)>,
    read: Option<Channel<News>>,
    input_loop: Option<LoopHandle<'static, Host>>,
    input_watch: Option<watch::Watch>,
}

/// What a program says, if it is there and ends well.
fn answer(program: &str, arguments: &[&str]) -> Option<String> {
    let output = Command::new("timeout")
        .args(["-k", "1", "3", program])
        .args(arguments)
        .output()
        .ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    output.status.success().then_some(text)
}

fn volume() -> Option<(f32, bool)> {
    answer("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"]).and_then(|text| system::volume(&text))
}

/// Whether there is Wi-Fi, and the connection in use.
fn network() -> (bool, Option<(String, bool)>) {
    answer("nmcli", &["-t", "-f", "TYPE,STATE,CONNECTION", "device"])
        .map(|text| system::network(&text))
        .unwrap_or_default()
}

/// No slow service can hold the rest of the panel hostage. Each initial
/// response owns only its controls and is discarded when the card closes.
fn probe(told: &Sender<News>) {
    let ask = |read: fn() -> News| {
        let reply = told.clone();
        thread::spawn(move || {
            let _ = reply.send(read());
        });
    };
    ask(|| News::Speaker(Revision::default(), volume()));
    ask(|| News::Sharing(nodalix_shell::share::active(), false));
    ask(|| {
        let (has_wifi, active) = network();
        let radio = has_wifi
            .then(|| answer("nmcli", &["radio", "wifi"]))
            .flatten()
            .map(|text| text.trim() == "enabled");
        News::Network(radio, active)
    });
    ask(|| {
        News::Bluetooth(
            answer("bluetoothctl", &["--timeout", "2", "show"])
                .filter(|text| text.contains("Powered:"))
                .map(|text| text.contains("Powered: yes")),
        )
    });
    ask(|| News::Profile(answer("powerprofilesctl", &["get"]).map(|text| text.trim().to_owned())));
    ask(|| {
        News::Quiet(
            answer(
                "gsettings",
                &["get", "org.gnome.desktop.notifications", "show-banners"],
            )
            .is_some_and(|text| text.trim() == "false"),
        )
    });
}

fn carry_out(action: &Action) {
    if let Action::Brightness(device, value) = action {
        if let Err(error) = devices::set_light(device, *value) {
            tracing::warn!(%error, "could not change the light");
        }
        return;
    }
    let session = std::env::var("XDG_SESSION_ID").ok();
    let Some(words) = system::command(action, session.as_deref()) else {
        return;
    };
    match action {
        Action::Power(Power::Lock) => nodalix_shell::open_view("nodalix-lock"),
        // Locked first, so that it wakes up asking for the password.
        Action::Power(Power::Suspend) => {
            if let Err(error) =
                nodalix_shell::locking::when_locked(|| nodalix_shell::launch(&words))
            {
                tracing::warn!(%error, "suspend cancelled because the lock was not confirmed");
            }
        }
        // These live on after this view has gone.
        Action::Settings | Action::Multitasking | Action::Power(_) => nodalix_shell::launch(&words),
        _ => {
            let Some((program, arguments)) = words.split_first() else {
                return;
            };
            let done = Command::new(program).args(arguments).status();
            if !done.is_ok_and(|status| status.success()) {
                tracing::warn!(?action, "could not be done");
            }
        }
    }
}

fn networks() -> Vec<wifi::Network> {
    wifi::list().unwrap_or_else(|error| {
        tracing::warn!(%error, "the networks are not listed");
        Vec::new()
    })
}

fn paired() -> Vec<bluetooth::Device> {
    bluetooth::list().unwrap_or_else(|error| {
        tracing::warn!(%error, "the devices are not listed");
        Vec::new()
    })
}

fn audio_devices() -> sound::Devices {
    sound::devices(&answer("wpctl", &["status"]).unwrap_or_default())
}

fn playback() -> mixer::Mixer {
    answer("pactl", &["--format=json", "list", "sink-inputs"])
        .map(|json| mixer::parse(&json))
        .unwrap_or_default()
}

fn sinks() -> Vec<mixer::Sink> {
    answer("pactl", &["--format=json", "list", "sinks"])
        .map(|json| mixer::sinks(&json))
        .unwrap_or_default()
}

fn pactl(args: &[String]) -> bool {
    Command::new("pactl")
        .args(args)
        .status()
        .is_ok_and(|s| s.success())
}

fn current_input(devices: &sound::Devices) -> Option<u32> {
    devices
        .inputs
        .iter()
        .find(|input| input.current)
        .map(|input| input.id)
}

fn audio_command(action: &Action) -> bool {
    let Some(words) = system::command(action, None) else {
        return false;
    };
    let Some((program, arguments)) = words.split_first() else {
        return false;
    };
    let ok = Command::new(program)
        .args(arguments)
        .status()
        .is_ok_and(|status| status.success());
    if !ok {
        tracing::warn!(?action, "PipeWire rejected the audio change");
    }
    ok
}

fn sound(revision: Revision, request: Option<(u32, bool, bool)>) -> News {
    let devices = audio_devices();
    let input = current_input(&devices);
    let microphone = input.and_then(|id| {
        answer("wpctl", &["get-volume", &id.to_string()]).and_then(|text| system::volume(&text))
    });
    let mic_failed = request.is_some_and(|(id, muted, accepted)| {
        !accepted || input != Some(id) || microphone.map(|(_, on)| on) != Some(muted)
    });
    News::Sound {
        revision,
        devices,
        volume: volume(),
        microphone,
        mic_failed,
    }
}

/// Does one of the things that take their time, telling what it finds.
fn take_time(action: &Action, told: &Sender<News>) {
    // Nobody is left to tell if the view has already closed.
    let tell = |news| {
        let _ = told.send(news);
    };
    match action {
        Action::Look(List::Networks) => {
            tell(News::Networks(networks()));
            // The card was asked to look again; this is what it saw.
            thread::sleep(Duration::from_secs(4));
            tell(News::Networks(networks()));
        }
        Action::Look(List::Devices) => tell(News::Paired(paired())),
        Action::Join(name, password) => {
            let password = password.as_ref().map(|secret| secret.0.as_str());
            let joined = wifi::join(name, password).unwrap_or_else(|error| {
                tracing::warn!(%error, "could not join the network");
                false
            });
            tell(News::Joined {
                refused: (!joined).then(|| name.clone()),
                network: network().1,
                found: networks(),
            });
        }
        Action::Connect(path, on) => {
            if let Err(error) = bluetooth::connect(path, *on) {
                tracing::warn!(%error, "the device did not answer");
            }
            tell(News::Paired(paired()));
        }
        _ => {}
    }
}

/// Does what is asked away from the drawing. A dragged slider asks far more often than
/// programs can be run, so only the latest of each kind that is waiting counts.
fn doer(told: Sender<News>) -> (mpsc::Sender<(Action, Revision)>, JoinHandle<()>) {
    let (sender, asked) = mpsc::channel::<(Action, Revision)>();
    let working = thread::spawn(move || {
        let mut slow = Vec::new();
        // Reuse the last device list across volume drags. A hotplug or a
        // route request refreshes it together with the streams below.
        let mut outputs = Vec::new();
        while let Ok((first, mut revision)) = asked.recv() {
            let mut waiting = vec![first];
            while let Ok((next, latest)) = asked.try_recv() {
                system::queue(&mut waiting, next);
                revision = latest;
            }
            // Read back once, after all changes in this batch have finished.
            let mut refresh = false;
            let mut check_speaker = false;
            let mut read_mixer = false;
            let mut read_sinks = false;
            let mut mixer_failed = false;
            let mut mic = None;
            for action in waiting {
                match action {
                    Action::Look(List::Sound) => {
                        refresh = true;
                        read_mixer = true;
                        read_sinks = true;
                    }
                    Action::RefreshMixer => read_mixer = true,
                    Action::Mix(ref target, change) => {
                        mixer_failed |= !playback().apply(target, change, pactl);
                        read_mixer = true;
                    }
                    Action::Route(ref target, ref output) => {
                        let available = sinks();
                        mixer_failed |= !playback().move_to(target, output, &available, pactl);
                        read_sinks = true;
                        read_mixer = true;
                    }
                    Action::Look(_) | Action::Join(..) | Action::Connect(..) => {
                        let told = told.clone();
                        slow.push(thread::spawn(move || take_time(&action, &told)));
                    }
                    Action::KeyboardLight(device, value) => {
                        if let Err(error) = devices::set_keyboard_light(&device, value) {
                            tracing::warn!(%error, "could not change the keyboard light");
                            let current = devices::keyboard_backlight(Path::new(devices::LEDS));
                            let _ = told.send(News::KeyboardFailed {
                                device,
                                value,
                                current,
                            });
                        }
                    }
                    Action::Sharing(on) => {
                        let (state, failed) = nodalix_shell::share::switch(on);
                        let _ = told.send(News::Sharing(state, failed));
                    }
                    Action::Send => nodalix_shell::open_view_with("nodalix-launcher", &["--share"]),
                    Action::Output(_) | Action::Input(_) => {
                        carry_out(&action);
                        refresh = true;
                    }
                    Action::Mic(id, muted) => {
                        // A headset might have been unplugged between painting and clicking.
                        let accepted =
                            current_input(&audio_devices()) == Some(id) && audio_command(&action);
                        mic = Some((id, muted, accepted));
                        refresh = true;
                    }
                    Action::Volume(_) | Action::RestoreVolume(_) | Action::Mute(_) => {
                        let ok = system::set_speaker(&action, audio_command);
                        check_speaker |= !ok || !matches!(action, Action::Volume(_));
                    }
                    _ => carry_out(&action),
                }
            }
            if read_sinks {
                outputs = sinks();
            }
            if read_mixer {
                let _ = told.send(News::Mixer(
                    revision.mixer,
                    playback().apps,
                    outputs.clone(),
                    mixer_failed,
                ));
            }
            if refresh {
                let _ = told.send(sound(revision, mic));
            } else if check_speaker {
                let _ = told.send(News::Speaker(revision, volume()));
            }
        }
        // What was started is seen through, so that nothing is left half done.
        for started in slow {
            if started.join().is_err() {
                tracing::warn!("something asked was not done");
            }
        }
    });
    (sender, working)
}

impl Quick {
    /// Start only on first disclosure. No polling, and no device reads while
    /// the sound list is folded. Closing quick settings drops the subscriber.
    fn follow_input(&mut self) {
        let Some(handle) = self.input_loop.take() else {
            return;
        };
        let Some((watching, changes)) =
            watch::mapped("env", &["LC_ALL=C", "pactl", "subscribe"], sound::refresh)
        else {
            return;
        };
        let added = handle.insert_source(changes, |event, (), host: &mut Host| {
            let app = &mut host.app;
            match event {
                Event::Msg(refresh) if app.view.sound_open() => {
                    // Refresh in the same queue as route changes. Keep showing
                    // the last confirmed state while the new reading is in flight.
                    if app.doer.send((refresh, app.status.revision)).is_err() {
                        tracing::warn!("the audio worker stopped");
                    }
                }
                Event::Msg(_) => {}
                Event::Closed => drop(app.input_watch.take()),
            }
        });
        match added {
            Ok(_) => self.input_watch = Some(watching),
            Err(error) => tracing::warn!(%error, "sound changes are not shown live"),
        }
    }
}

impl App for Quick {
    // Its own switch changes the desktop's light or dark while it is open.
    const LASTS: bool = true;

    fn ui(&mut self, ui: &mut egui::Ui, palette: &Palette, _: Option<&wl_seat::WlSeat>) -> bool {
        match self.view.show(ui, palette, &self.status) {
            Outcome::Stay => true,
            Outcome::Close => false,
            Outcome::Act(Action::Mosaic(enabled)) => {
                self.mosaic.set(enabled);
                true
            }
            Outcome::Act(action) => {
                if action == Action::Look(List::Sound) {
                    self.follow_input();
                }
                self.status.take(&action);
                let leaves = matches!(
                    action,
                    Action::Settings
                        | Action::Multitasking
                        | Action::Send
                        | Action::Power(Power::Lock | Power::Suspend | Power::LogOut)
                );
                if self.doer.send((action, self.status.revision)).is_err() {
                    tracing::warn!("nothing is doing what is asked");
                }
                ui.ctx().request_repaint();
                !leaves
            }
        }
    }

    fn shape(&self) -> Option<host::Shape> {
        self.view
            .card
            .map(|(body, whole)| host::Shape::card(body, whole))
    }

    fn watch(&mut self, handle: &LoopHandle<'static, Host>) {
        self.input_loop = Some(handle.clone());
        let Some(read) = self.read.take() else {
            return;
        };
        let added = handle.insert_source(read, |event, (), host: &mut Host| {
            if let Event::Msg(news) = event {
                let sound = matches!(news, News::Speaker(..))
                    && host.app.status.volume.is_none()
                    && host.app.view.sound_open();
                host.app.status.hear(news);
                if sound && host.app.status.volume.is_some() {
                    host.app.follow_input();
                    if host
                        .app
                        .doer
                        .send((Action::Look(List::Sound), host.app.status.revision))
                        .is_err()
                    {
                        tracing::warn!("the audio worker stopped");
                    }
                }
                host.redraw();
            }
        });
        if let Err(error) = added {
            tracing::warn!(%error, "the machine's state is not shown");
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arg = std::env::args_os().nth(1);
    let mode = arg.as_deref().and_then(std::ffi::OsStr::to_str);
    if mode == Some("--local-send-service") {
        return Err(nodalix_shell::share::service().into());
    }
    let filter =
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let (told, news) = channel();
    probe(&told);
    let (doer, working) = doer(told);
    let mut app = Quick {
        mosaic: mosaic::Mosaic::default(),
        // What is quick to know is there from the first frame.
        status: Status {
            keyboard: devices::keyboard_backlight(Path::new(devices::LEDS)),
            session: std::env::var_os("NODALIX_SESSION").is_some()
                && std::env::var_os("XDG_SESSION_ID").is_some(),
            dark: theme::mode() == Mode::Dark,
            battery: system::battery(Path::new(battery::SUPPLIES)),
            brightness: system::backlight(Path::new("/sys/class/backlight")),
            ..Status::default()
        },
        view: View::initial(mode == Some("--sound")),
        doer,
        read: Some(news),
        input_loop: None,
        input_watch: None,
    };
    let surface = Surface {
        // The engine knows the card by this name: there is only ever one.
        namespace: "quick",
        layer: Layer::Overlay,
        anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
        width: 0,
        height: 0,
        margin_bottom: 0,
        // Below the bar, not under it.
        exclusive_zone: 0,
        keyboard: KeyboardInteractivity::Exclusive,
    };
    host::run(surface, |globals, queue| {
        app.mosaic = mosaic::Mosaic::bind(globals, queue);
        app
    })?;
    // The sender went with the view; what was still waiting is done before leaving.
    if working.join().is_err() {
        tracing::warn!("something asked was not done");
    }
    Ok(())
}
