// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodalix's quick settings: sound, light, networks, Bluetooth, battery, power. It opens over
//! the windows like the application view, does what is asked and leaves.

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
                channel::{Channel, Event, channel},
            },
            client::protocol::wl_seat,
        },
        shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer},
    },
};

use crate::{
    system::{Action, Power, Status},
    view::{Outcome, View},
};

type Host = host::Host<Quick>;

struct Quick {
    status: Status,
    view: View,
    doer: mpsc::Sender<Action>,
    read: Option<Channel<Status>>,
}

/// What a program says, if it is there and ends well.
fn answer(program: &str, arguments: &[&str]) -> Option<String> {
    let output = Command::new(program).args(arguments).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    output.status.success().then_some(text)
}

/// Asks the machine how it stands. Each answer may take a moment.
fn read() -> Status {
    let (has_wifi, network) = answer("nmcli", &["-t", "-f", "TYPE,STATE,CONNECTION", "device"])
        .map(|text| system::network(&text))
        .unwrap_or_default();
    Status {
        volume: answer("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"])
            .and_then(|text| system::volume(&text)),
        brightness: system::backlight(Path::new("/sys/class/backlight")),
        wifi: has_wifi
            .then(|| answer("nmcli", &["radio", "wifi"]))
            .flatten()
            .map(|text| text.trim() == "enabled"),
        network,
        bluetooth: answer("bluetoothctl", &["--timeout", "2", "show"])
            .filter(|text| text.contains("Powered:"))
            .map(|text| text.contains("Powered: yes")),
        battery: system::battery(Path::new(battery::SUPPLIES)),
        profile: answer("powerprofilesctl", &["get"]).map(|text| text.trim().to_owned()),
        dark: theme::mode() == Mode::Dark,
        quiet: answer(
            "gsettings",
            &["get", "org.gnome.desktop.notifications", "show-banners"],
        )
        .is_some_and(|text| text.trim() == "false"),
        session: std::env::var_os("NODALIX_SESSION").is_some()
            && std::env::var_os("XDG_SESSION_ID").is_some(),
    }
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
            nodalix_shell::open_view("nodalix-lock");
            thread::sleep(Duration::from_secs(1));
            nodalix_shell::launch(&words);
        }
        // These live on after this view has gone.
        Action::Settings | Action::Power(_) => nodalix_shell::launch(&words),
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

/// Does what is asked away from the drawing. A dragged slider asks far more often than
/// programs can be run, so only the latest of each kind that is waiting counts.
fn doer() -> (mpsc::Sender<Action>, JoinHandle<()>) {
    let (sender, asked) = mpsc::channel::<Action>();
    let working = thread::spawn(move || {
        while let Ok(first) = asked.recv() {
            let mut waiting = vec![first];
            while let Ok(next) = asked.try_recv() {
                system::queue(&mut waiting, next);
            }
            for action in &waiting {
                carry_out(action);
            }
        }
    });
    (sender, working)
}

impl App for Quick {
    // Its own switch changes the desktop's light or dark while it is open.
    const LASTS: bool = true;

    fn ui(&mut self, ui: &mut egui::Ui, palette: &Palette, _: Option<&wl_seat::WlSeat>) -> bool {
        match self.view.show(ui, palette, &self.status) {
            Outcome::Stay => true,
            Outcome::Close => false,
            Outcome::Act(action) => {
                self.status.take(&action);
                let leaves = matches!(
                    action,
                    Action::Settings | Action::Power(Power::Lock | Power::Suspend | Power::LogOut)
                );
                if self.doer.send(action).is_err() {
                    tracing::warn!("nothing is doing what is asked");
                }
                ui.ctx().request_repaint();
                !leaves
            }
        }
    }

    fn watch(&mut self, handle: &LoopHandle<'static, Host>) {
        let Some(read) = self.read.take() else {
            return;
        };
        let added = handle.insert_source(read, |event, (), host: &mut Host| {
            if let Event::Msg(status) = event {
                host.app.status = status;
                host.redraw();
            }
        });
        if let Err(error) = added {
            tracing::warn!(%error, "the machine's state is not shown");
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let filter =
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let (told, status) = channel();
    thread::spawn(move || {
        // Nobody is left to tell if the view has already closed.
        let _ = told.send(read());
    });
    let (doer, working) = doer();
    let app = Quick {
        // What is quick to know is there from the first frame.
        status: Status {
            battery: system::battery(Path::new(battery::SUPPLIES)),
            brightness: system::backlight(Path::new("/sys/class/backlight")),
            ..Status::default()
        },
        view: View::default(),
        doer,
        read: Some(status),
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
    host::run(surface, |_, _| app)?;
    // The sender went with the view; what was still waiting is done before leaving.
    if working.join().is_err() {
        tracing::warn!("something asked was not done");
    }
    Ok(())
}
