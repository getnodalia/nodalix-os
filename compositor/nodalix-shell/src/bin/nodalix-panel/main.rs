// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodalix's top bar. A program of its own on the layer-shell protocol, so that if it fails the
//! session and its windows stay.

mod appearance;
mod bar;
mod clock;
mod desktop;
mod media;
mod now;
mod scroll;
mod widgets;
mod workspaces;

use std::time::Duration;

use nodalia_theme::Palette;
use nodalix_shell::{
    host::{self, App, Surface},
    status::{self, Source, Status},
    toolkit::{
        reexports::{
            calloop::{
                LoopHandle,
                channel::{self, Event},
            },
            client::{QueueHandle, globals::GlobalList, protocol::wl_seat},
        },
        shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer},
    },
    watch::{self, Watch},
    windows::{HasWindows, Windows},
};

use crate::{bar::Click, workspaces::WorkspaceList};

type Host = host::Host<Panel>;

struct Panel {
    spanish: bool,
    strip: Option<bar::Backdrop>,
    status: Status,
    sources: Vec<media::Source>,
    controls: Option<std::sync::mpsc::SyncSender<media::Request>>,
    /// When the clock's menu was last opened: what has come since is news.
    seen: i64,
    /// Tells the reader of the status to look again.
    look: Option<status::Follow>,
    /// Kept so that they are stopped with the bar.
    watching: Vec<Watch>,
    windows: Windows,
    workspaces: WorkspaceList,
}

impl Panel {
    fn bind(globals: &GlobalList, queue: &QueueHandle<Host>) -> Self {
        Self {
            strip: None,
            spanish: clock::spanish(|name| std::env::var(name).ok()),
            status: Status::default(),
            sources: Vec::new(),
            controls: None,
            seen: chrono::Utc::now().timestamp(),
            look: None,
            watching: Vec::new(),
            windows: Windows::bind(globals, queue),
            workspaces: WorkspaceList::bind(globals, queue),
        }
    }
}

impl HasWindows for Panel {
    fn windows(&mut self) -> &mut Windows {
        &mut self.windows
    }
}

impl App for Panel {
    const LASTS: bool = true;

    fn ui(&mut self, ui: &mut egui::Ui, palette: &Palette, seat: Option<&wl_seat::WlSeat>) -> bool {
        let time = clock::label(chrono::Local::now().naive_local(), self.spanish);
        let windows: Vec<bar::Entry> = self
            .windows
            .list()
            .into_iter()
            .map(|window| bar::Entry {
                id: window.id,
                name: window.name(),
                active: window.active,
            })
            .collect();
        let contents = bar::Contents {
            strip: self.strip.as_mut().map(|strip| strip.fit(ui.max_rect())),
            workspaces: &self.workspaces.active(),
            windows: &windows,
            time: &time,
            status: &self.status,
            unread: self.status.newest > self.seen,
            sources: &self.sources,
        };
        let clicked = bar::draw(ui, palette, &contents);
        match clicked {
            Some(Click::Apps) => nodalix_shell::open_view("nodalix-launcher"),
            Some(Click::Quick) => nodalix_shell::open_view("nodalix-quick"),
            Some(Click::Mixer) => nodalix_shell::open_view_with("nodalix-quick", &["--sound"]),
            Some(Click::ToggleQuiet) => {
                let enable = self.status.quiet;
                std::thread::spawn(move || {
                    if !widgets::policy::set_banners(enable) {
                        tracing::warn!("could not change notification banners");
                    }
                });
            }
            Some(Click::Volume(up)) => {
                let key = if up { "volume-up" } else { "volume-down" };
                nodalix_shell::open_view_with("nodalix-osd", &[key]);
            }
            Some(Click::ToggleMute) => nodalix_shell::launch(&[
                "wpctl".into(),
                "set-mute".into(),
                "@DEFAULT_AUDIO_SINK@".into(),
                "toggle".into(),
            ]),
            Some(Click::Playback(at, command)) => {
                if let Some(source) = self.sources.get(at)
                    && source.allows(command)
                    && let Some(control) = &self.controls
                    && let Err(error) =
                        control.try_send(media::Request::Control(source.owner.clone(), command))
                {
                    tracing::warn!(%error,"playback controller busy");
                }
            }
            Some(Click::Clock) => {
                self.seen = chrono::Utc::now().timestamp();
                nodalix_shell::open_view("nodalix-clock");
                ui.ctx().request_repaint();
            }
            Some(Click::Window(id)) => {
                if let Some(seat) = seat {
                    self.windows.activate(id, seat);
                }
            }
            Some(Click::Workspace(position)) => self.workspaces.activate(position),
            None => {}
        }
        true
    }

    fn next_change(&self) -> Option<Duration> {
        Some(clock::until_next_minute(chrono::Local::now().naive_local()))
    }

    fn watch(&mut self, handle: &LoopHandle<'static, Host>) {
        match std::env::var("NODALIX_PANEL_STRIP").as_deref() {
            Ok("1") => follow_wallpaper(handle, false),
            Ok("2") => follow_wallpaper(handle, true),
            _ => {}
        }
        let (publish, updates) = channel::channel();
        match handle.insert_source(updates, |event, (), host: &mut Host| {
            if let Event::Msg(sources) = event {
                host.app.sources = sources;
                host.redraw();
            }
        }) {
            Ok(_) => {
                self.controls = Some(media::follow(move |sources| publish.send(sources).is_ok()))
            }
            Err(error) => tracing::warn!(%error,"now playing unavailable"),
        }
        let (sender, told) = channel::channel();
        let added = handle.insert_source(told, |event, (), host: &mut Host| {
            if let Event::Msg(status) = event {
                host.app.status = status;
                host.redraw();
            }
        });
        if let Err(error) = added {
            tracing::warn!(%error, "the status is not shown");
            return;
        }
        self.look = Some(status::follow(move |status| sender.send(status).is_ok()));
        // What says at once that something has changed, ahead of the next look.
        type Watched<'a> = (Source, &'a str, &'a [&'a str], fn(&str) -> bool);
        let watched: [Watched; 2] = [
            // Its words are read, so they are asked for untranslated.
            (
                Source::Sound,
                "env",
                &["LC_ALL=C", "pactl", "subscribe"],
                status::about_sound,
            ),
            (
                Source::Quiet,
                "gsettings",
                &["monitor", "org.gnome.desktop.notifications", "show-banners"],
                |_| true,
            ),
        ];
        for (source, program, arguments, keep) in watched {
            let media = self.controls.clone();
            let Some((watching, changes)) = watch::mapped(program, arguments, move |line| {
                if matches!(source, Source::Sound)
                    && line.contains(" on sink-input #")
                    && let Some(media) = &media
                {
                    let _ = media.try_send(media::Request::Streams);
                }
                keep(line).then_some(())
            }) else {
                continue;
            };
            let added = handle.insert_source(changes, move |event, (), host: &mut Host| {
                if let Some(look) = &host.app.look {
                    match event {
                        Event::Msg(()) => look.changed(source),
                        Event::Closed => look.monitoring(source, false),
                    }
                }
            });
            match added {
                Ok(_) => {
                    self.watching.push(watching);
                    if let Some(look) = &self.look {
                        look.monitoring(source, true);
                    }
                }
                Err(error) => tracing::warn!(program, %error, "changes are not heard of"),
            }
        }
    }
}

/// A complete range map fits in one datagram. The original, always-readable
/// fallback remains available when this panel runs on another compositor.
fn follow_wallpaper(handle: &LoopHandle<'static, Host>, colors: bool) {
    use std::io::Read;
    let (sender, changes) = channel::channel();
    let added = handle.insert_source(changes, |event, (), host: &mut Host| {
        if let Event::Msg(strip) = event {
            host.app.strip = Some(bar::Backdrop::new(strip));
            host.redraw();
        }
    });
    if let Err(error) = added {
        tracing::warn!(%error, "wallpaper changes are not heard");
        return;
    }
    std::thread::spawn(move || {
        let mut input = std::io::stdin().lock();
        let mut packet = [0; 160];
        let len = if colors { 160 } else { 64 };
        while input.read_exact(&mut packet[..len]).is_ok() {
            let Some(strip) = bar::Samples::decode(&packet[..len]) else {
                break;
            };
            if sender.send(strip).is_err() {
                break;
            }
        }
    });
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let filter =
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    tracing_subscriber::fmt().with_env_filter(filter).init();

    if std::env::args().nth(1).as_deref() == Some("--settings-portal") {
        return appearance::serve();
    }
    if std::env::args().nth(1).as_deref() == Some("--widgets") {
        return desktop::run();
    }
    nodalix_shell::open_view_with("nodalix-panel", &["--widgets"]);

    let surface = Surface {
        namespace: "panel",
        layer: Layer::Top,
        anchor: Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
        width: 0,
        height: bar::HEIGHT,
        margin_bottom: 0,
        exclusive_zone: bar::HEIGHT as i32,
        keyboard: KeyboardInteractivity::None,
    };
    host::run_everywhere(surface, Panel::bind)
}
