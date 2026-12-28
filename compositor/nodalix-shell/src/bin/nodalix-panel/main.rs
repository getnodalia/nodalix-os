// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodalix's top bar. A program of its own on the layer-shell protocol, so that if it fails the
//! session and its windows stay.

mod bar;
mod clock;
mod workspaces;

use std::{path::Path, sync::mpsc::Sender, time::Duration};

use nodalia_theme::Palette;
use nodalix_shell::{
    apps, battery,
    host::{self, App, Surface},
    icons,
    status::{self, Status},
    theme,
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
    logo_revision: u64,
    status: Status,
    /// When the clock's menu was last opened: what has come since is news.
    seen: i64,
    /// Tells the reader of the status to look again.
    look: Option<Sender<()>>,
    /// Kept so that they are stopped with the bar.
    watching: Vec<Watch>,
    windows: Windows,
    workspaces: WorkspaceList,
}

impl Panel {
    /// Each screen has its own NodUI texture namespace. Resolve the real theme asset
    /// on the first frame and on style changes only, including a cached missing logo.
    fn logo(&self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        type Logo = (u64, Option<egui::TextureHandle>);
        let key = egui::Id::new("nodalix-panel-logo");
        if let Some((revision, image)) = ctx.data(|data| data.get_temp::<Logo>(key))
            && revision == self.logo_revision
        {
            return image;
        }
        let dirs = apps::data_dirs(|key| std::env::var(key).ok());
        let themes = icons::themes(theme::icon_theme(), &dirs);
        let image = icons::find("nodalix-logo", &dirs, &themes)
            .and_then(|path| icons::render(&path, 64))
            .map(|rgba| {
                let image = egui::ColorImage::from_rgba_premultiplied([64, 64], &rgba);
                ctx.load_texture("nodalix-logo", image, egui::TextureOptions::LINEAR)
            });
        ctx.data_mut(|data| data.insert_temp(key, (self.logo_revision, image.clone())));
        image
    }

    fn bind(globals: &GlobalList, queue: &QueueHandle<Host>) -> Self {
        Self {
            logo_revision: 0,
            spanish: clock::spanish(|name| std::env::var(name).ok()),
            status: Status::default(),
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

    fn icons_changed(&mut self) {
        self.logo_revision = self.logo_revision.wrapping_add(1);
    }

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
        let battery = battery::battery(Path::new(battery::SUPPLIES));
        let logo = self.logo(ui.ctx());
        let contents = bar::Contents {
            logo: logo.as_ref(),
            workspaces: &self.workspaces.active(),
            windows: &windows,
            time: &time,
            status: &self.status,
            battery,
            unread: self.status.newest > self.seen,
        };
        let clicked = bar::draw(ui, palette, &contents);
        match clicked {
            Some(Click::Apps) => nodalix_shell::open_view("nodalix-launcher"),
            Some(Click::Quick) => nodalix_shell::open_view("nodalix-quick"),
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
        type Watched<'a> = (&'a str, &'a [&'a str], fn(&str) -> bool);
        let watched: [Watched; 2] = [
            // Its words are read, so they are asked for untranslated.
            (
                "env",
                &["LC_ALL=C", "pactl", "subscribe"],
                status::about_sound,
            ),
            (
                "gsettings",
                &["monitor", "org.gnome.desktop.notifications", "show-banners"],
                |_| true,
            ),
        ];
        for (program, arguments, keep) in watched {
            let Some((watching, changes)) = watch::matching(program, arguments, keep) else {
                continue;
            };
            let added = handle.insert_source(changes, |event, (), host: &mut Host| {
                if let Event::Msg(()) = event
                    && let Some(look) = &host.app.look
                {
                    // It is gone only if its thread is, and then nothing is to be done.
                    let _ = look.send(());
                }
            });
            match added {
                Ok(_) => self.watching.push(watching),
                Err(error) => tracing::warn!(program, %error, "changes are not heard of"),
            }
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let filter =
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    tracing_subscriber::fmt().with_env_filter(filter).init();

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
