// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodalix's top bar. A program of its own on the layer-shell protocol, so that if it fails the
//! session and its windows stay.

mod bar;
mod clock;
mod workspaces;

use std::{
    path::Path,
    sync::mpsc::{self, Sender},
    time::Duration,
};

use nodalia_theme::Palette;
use nodalix_shell::{
    appmenu::{AppMenu, HasAppMenu},
    apps::{self, Entry},
    battery,
    host::{self, App, Surface},
    menu::{self, Node},
    menu_bus,
    status::{self, Status},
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
};

use crate::{bar::Click, workspaces::WorkspaceList};

type Host = host::Host<Panel>;

struct Panel {
    spanish: bool,
    status: Status,
    /// When the clock's menu was last opened: what has come since is news.
    seen: i64,
    /// Tells the reader of the status to look again.
    look: Option<Sender<()>>,
    /// Kept so that they are stopped with the bar.
    watching: Vec<Watch>,
    workspaces: WorkspaceList,
    app_menu: AppMenu,
    apps: Vec<Entry>,
    /// The menus the reader last sent, with the window they are of.
    tree: (String, Vec<Node>),
    /// Tells the menu reader of each window that comes into use.
    reader: Option<Sender<Vec<(String, String)>>>,
}

impl Panel {
    fn bind(globals: &GlobalList, queue: &QueueHandle<Host>) -> Self {
        Self {
            spanish: clock::spanish(|name| std::env::var(name).ok()),
            status: Status::default(),
            seen: chrono::Utc::now().timestamp(),
            look: None,
            watching: Vec::new(),
            workspaces: WorkspaceList::bind(globals, queue),
            // Without a reader the programs keep their own menu bars.
            app_menu: AppMenu::bind(globals, queue, menu_bus::available()),
            apps: apps::scan(
                &apps::data_dirs(|name| std::env::var(name).ok()),
                &apps::language(),
            ),
            tree: Default::default(),
            reader: None,
        }
    }

    fn menus(&self) -> Vec<Node> {
        menu::of_window(self.app_menu.window(), &self.apps, &self.tree)
    }
}

impl HasAppMenu for Panel {
    fn app_menu(&mut self) -> &mut AppMenu {
        &mut self.app_menu
    }

    fn window_changed(&mut self) {
        let window = self.app_menu.window();
        if let Some(reader) = &self.reader
            && !window.is_empty()
        {
            // It is gone only if its thread is, and then nothing is to be done.
            let _ = reader.send(window.to_vec());
        }
    }
}

impl App for Panel {
    const LASTS: bool = true;

    fn ui(&mut self, ui: &mut egui::Ui, palette: &Palette, _: Option<&wl_seat::WlSeat>) -> bool {
        let time = clock::label(chrono::Local::now().naive_local(), self.spanish);
        let menus: Vec<String> = self.menus().into_iter().map(|menu| menu.label).collect();
        let battery = battery::battery(Path::new(battery::SUPPLIES));
        let contents = bar::Contents {
            workspaces: &self.workspaces.active(),
            menus: &menus,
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
            Some(Click::Menu { index, left }) => nodalix_shell::open_view_with(
                "nodalix-menu",
                &[index.to_string(), left.to_string()],
            ),
            Some(Click::Workspace(position)) => self.workspaces.activate(position),
            None => {}
        }
        true
    }

    fn next_change(&self) -> Option<Duration> {
        Some(clock::until_next_minute(chrono::Local::now().naive_local()))
    }

    fn watch(&mut self, handle: &LoopHandle<'static, Host>) {
        self.follow_menus(handle);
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

impl Panel {
    /// Tells the menu reader of the window in use and hears the menus it sends back.
    fn follow_menus(&mut self, handle: &LoopHandle<'static, Host>) {
        if !menu_bus::available() {
            return;
        }
        let bus = match zbus::blocking::Connection::session() {
            Ok(bus) => bus,
            Err(error) => return tracing::warn!(%error, "no menus: there is no session bus"),
        };
        let (sender, heard) = channel::channel::<String>();
        let added = handle.insert_source(heard, |event, (), host: &mut Host| {
            if let Event::Msg(told) = event
                && let Some(tree) = menu::parse(&told)
            {
                host.app.tree = tree;
                host.redraw();
            }
        });
        if let Err(error) = added {
            return tracing::warn!(%error, "no menus");
        }
        menu_bus::listen(bus.clone(), move |tree| sender.send(tree).is_ok());
        let (reader, windows) = mpsc::channel();
        menu_bus::follow(bus, windows);
        self.reader = Some(reader);
        self.window_changed();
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
