// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodalix's notifications: the service on the bus and the banners under the bar. A program
//! of its own on the layer-shell protocol, like the bar.

mod model;
mod server;
mod view;

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use nodalia_theme::Palette;
use nodalix_shell::{
    apps,
    host::{self, App, Shape, Surface},
    icons, theme,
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
    model::{Notice, Queue},
    server::{Asked, Service, Shared, lock},
    view::{Click, View},
};

/// Icons come from any program: nothing larger than this is read.
const LARGEST_ICON: u64 = 4 * 1024 * 1024;

type Host = host::Host<Notifications>;

struct Notifications {
    queue: Queue,
    view: View,
    service: Service,
    history: Shared,
    asked: Option<Channel<Asked>>,
    data_dirs: Vec<PathBuf>,
    themes: Vec<String>,
}

/// "Do not disturb" is the desktop's switch for banners.
fn quiet() -> bool {
    std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.notifications", "show-banners"])
        .output()
        .is_ok_and(|output| output.stdout.starts_with(b"false"))
}

impl Notifications {
    fn take(&mut self, asked: Asked) {
        match asked {
            Asked::Show(notice, timeout) => {
                if notice.passing {
                    // A transient replacement must not leave the old action live.
                    if lock(&self.history).remove(notice.id) {
                        self.service.changed();
                    }
                } else {
                    let at = chrono::Utc::now().timestamp();
                    lock(&self.history).add(&notice, at);
                    self.service.changed();
                }
                if quiet() && !notice.critical {
                    self.queue.remove(notice.id);
                    self.service.closed(notice.id, model::EXPIRED);
                    return;
                }
                self.view.forget(notice.id);
                let lasts = model::lasts(timeout, notice.critical);
                if let Some(pushed) = self.queue.add(*notice, lasts, Instant::now()) {
                    self.service.closed(pushed, model::EXPIRED);
                }
            }
            Asked::Close(id) => {
                lock(&self.history).remove(id);
                self.service.changed();
                if self.queue.remove(id) {
                    self.service.closed(id, model::CLOSED);
                }
            }
            Asked::Activate(id) => {
                self.service.invoked(id, "default");
                self.dismiss(id);
            }
            Asked::Open(key) => self.handle_inbox(&[key], true),
            Asked::Dismiss(keys) => self.handle_inbox(&keys, false),
        }
    }

    fn handle_inbox(&mut self, keys: &[u32], open: bool) {
        let ids = lock(&self.history).take(keys, open);
        for id in ids {
            if open {
                self.service.invoked(id, "default");
            }
            if self.queue.remove(id) {
                self.service.closed(id, model::DISMISSED);
            }
        }
        // One signal per gesture, including a stale gesture needing a refresh.
        self.service.changed();
    }

    fn dismiss(&mut self, id: u32) {
        lock(&self.history).remove(id);
        self.service.changed();
        if self.queue.remove(id) {
            self.service.closed(id, model::DISMISSED);
        }
    }
}

impl App for Notifications {
    const LASTS: bool = true;

    fn icons_changed(&mut self) {
        let themes = icons::themes(theme::icon_theme(), &self.data_dirs);
        if self.themes != themes {
            self.themes = themes;
            self.view.refresh_icons();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, palette: &Palette, _: Option<&wl_seat::WlSeat>) -> bool {
        let now = Instant::now();
        if self.view.hovered {
            self.queue.hold(now);
        }
        for id in self.queue.expire(now) {
            self.service.closed(id, model::EXPIRED);
        }
        let (data_dirs, themes) = (&self.data_dirs, &self.themes);
        let mut draw = |notice: &Notice, side: u32| {
            let file = icons::find(&notice.icon, data_dirs, themes)?;
            let small = std::fs::metadata(&file).is_ok_and(|file| file.len() <= LARGEST_ICON);
            small.then(|| icons::render(&file, side)).flatten()
        };
        match self.view.show(ui, palette, self.queue.list(), &mut draw) {
            Some(Click::Dismiss(id)) => {
                self.dismiss(id);
                ui.ctx().request_repaint();
            }
            Some(Click::Act(id, action)) => {
                self.service.invoked(id, &action);
                self.dismiss(id);
                ui.ctx().request_repaint();
            }
            None => {}
        }
        true
    }

    fn next_change(&self) -> Option<Duration> {
        self.queue
            .next(Instant::now())
            .map(|wait| wait.max(Duration::from_millis(1)))
    }

    fn shape(&self) -> Option<Shape> {
        let height = self.view.height().ceil() as u32;
        // A surface cannot be empty: with nothing to say it is one point nobody can touch.
        let size = if height == 0 {
            (1, 1)
        } else {
            (view::WIDTH as u32, height)
        };
        let body = if height == 0 {
            [0, 0, 0, 0]
        } else {
            [0, 0, view::WIDTH as i32, height as i32]
        };
        Some(Shape {
            size,
            body,
            extra: None,
        })
    }

    fn watch(&mut self, handle: &LoopHandle<'static, Host>) {
        let Some(asked) = self.asked.take() else {
            return;
        };
        let added = handle.insert_source(asked, |event, (), host: &mut Host| {
            if let Event::Msg(asked) = event {
                host.app.take(asked);
                host.redraw();
            }
        });
        if let Err(error) = added {
            tracing::error!(%error, "no notification will be shown");
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let filter =
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let (banners, asked) = channel();
    let history = Shared::default();
    let service = Service::start(banners, history.clone())?;
    let data_dirs = apps::data_dirs(|name| std::env::var(name).ok());
    let app = Notifications {
        queue: Queue::default(),
        view: View::default(),
        service,
        history,
        asked: Some(asked),
        themes: icons::themes(theme::icon_theme(), &data_dirs),
        data_dirs,
    };
    let surface = Surface {
        namespace: "notifications",
        layer: Layer::Top,
        // Under the middle of the bar, where GNOME Shell shows them.
        anchor: Anchor::TOP,
        width: 1,
        height: 1,
        margin_bottom: 0,
        exclusive_zone: 0,
        keyboard: KeyboardInteractivity::None,
    };
    host::run(surface, |_, _| app)
}
