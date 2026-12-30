// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodalix's dock: the pinned and the open applications at the bottom of the screen. A
//! program of its own on the layer-shell protocol, like the bar; the engine hides it when a
//! window needs the room.

mod model;
mod pins;
mod view;

use std::{collections::HashMap, path::PathBuf};

use nodalia_theme::Palette;
use nodalix_shell::{
    apps::{self, Entry},
    host::{self, App, Screen, Shape, Surface},
    icons, theme,
    toolkit::{
        reexports::{
            calloop::{LoopHandle, channel::Event},
            client::{QueueHandle, globals::GlobalList, protocol::wl_seat},
        },
        shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer},
    },
    watch::Watch,
    windows::{HasWindows, Windows},
};

use crate::{
    model::{Action, Item},
    view::{Click, View},
};

/// The room between the dock and the edge of the screen.
const MARGIN: i32 = 8;

type Host = host::Host<Dock>;

struct Dock {
    apps: Vec<Entry>,
    data_dirs: Vec<PathBuf>,
    themes: Vec<String>,
    pins: Vec<String>,
    windows: Windows,
    /// What is kept for the dock of each screen: its open menu and its pictures.
    views: HashMap<Screen, View>,
    /// The screen whose dock is being drawn or measured.
    screen: Screen,
    /// Kept so that it is stopped with the dock.
    watching: Option<Watch>,
}

impl Dock {
    fn new(globals: &GlobalList, queue: &QueueHandle<Host>) -> Self {
        let data_dirs = apps::data_dirs(|name| std::env::var(name).ok());
        let language = apps::language();
        Self {
            apps: apps::scan(&data_dirs, &language),
            themes: icons::themes(theme::setting("icon-theme"), &data_dirs),
            data_dirs,
            pins: pins::read(),
            windows: Windows::bind(globals, queue),
            views: HashMap::new(),
            screen: 0,
            watching: None,
        }
    }

    fn items(&self) -> Vec<Item> {
        model::items(&self.pins, &self.apps, &self.windows.list())
    }

    fn start(&self, entry: usize) {
        if let Some(entry) = self.apps.get(entry) {
            nodalix_shell::launch(&entry.exec);
        }
    }
}

impl HasWindows for Dock {
    fn windows(&mut self) -> &mut Windows {
        &mut self.windows
    }
}

impl App for Dock {
    const LASTS: bool = true;

    fn turn_to(&mut self, screen: Screen) {
        self.screen = screen;
    }

    fn forget(&mut self, screen: Screen) {
        self.views.remove(&screen);
    }

    fn ui(&mut self, ui: &mut egui::Ui, palette: &Palette, seat: Option<&wl_seat::WlSeat>) -> bool {
        let items = self.items();
        let (apps, data_dirs, themes) = (&self.apps, &self.data_dirs, &self.themes);
        let mut draw = |item: &Item, side: u32| {
            // A window no application claims may still have an icon under its own name.
            let name = item
                .entry
                .and_then(|entry| apps.get(entry))
                .and_then(|app| app.icon.as_deref())
                .unwrap_or(&item.id);
            let file = icons::find(name, data_dirs, themes)?;
            icons::render(&file, side)
        };
        let view = self.views.entry(self.screen).or_default();
        let was_open = view.menu_open();
        let clicked = view.show(ui, palette, &items, &mut draw);
        let open = view.menu_open();
        match clicked {
            Some(Click::Item(index)) => {
                let Some(item) = items.get(index) else {
                    return true;
                };
                match model::press(item, &self.windows.list()) {
                    Action::Launch(entry) => self.start(entry),
                    Action::Activate(id) => {
                        if let Some(seat) = seat {
                            self.windows.activate(id, seat);
                        }
                    }
                    Action::Nothing => {}
                }
            }
            Some(Click::NewWindow(index)) => {
                if let Some(entry) = items.get(index).and_then(|item| item.entry) {
                    self.start(entry);
                }
            }
            Some(Click::Pin(index)) => {
                if let Some(item) = items.get(index) {
                    self.pins = model::toggled(&self.pins, &item.id);
                    pins::write(&self.pins);
                    ui.ctx().request_repaint();
                }
            }
            Some(Click::Apps) => nodalix_shell::open_view("nodalix-launcher"),
            Some(Click::Move { index, before }) => {
                if let Some(item) = items.get(index) {
                    let before = before.and_then(|index| items.get(index));
                    let before = before.map(|item| item.id.as_str());
                    self.pins = model::moved(&self.pins, &item.id, before);
                    pins::write(&self.pins);
                    ui.ctx().request_repaint();
                }
            }
            None => {}
        }
        // The area that answers grows with the menu, which takes another frame to be told.
        if was_open != open {
            ui.ctx().request_repaint();
        }
        true
    }

    fn shape(&self) -> Option<Shape> {
        let items = self.items();
        let pill = view::pill(&items);
        let (left, width) = (pill.left() as i32, pill.width() as i32);
        Some(Shape {
            size: view::size(&items),
            body: [left, pill.top() as i32, width, pill.height() as i32],
            // The room over the pill, where the menu is.
            extra: self
                .views
                .get(&self.screen)
                .is_some_and(View::menu_open)
                .then_some([left, 0, width, pill.top() as i32]),
        })
    }

    fn watch(&mut self, handle: &LoopHandle<'static, Host>) {
        let Some((watching, channel)) = pins::watch() else {
            return;
        };
        let added = handle.insert_source(channel, |event, (), host: &mut Host| {
            if let Event::Msg(()) = event {
                host.app.pins = pins::read();
                host.redraw();
            }
        });
        match added {
            Ok(_) => self.watching = Some(watching),
            Err(error) => tracing::warn!(%error, "the pins are not watched"),
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let filter =
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let surface = Surface {
        // The engine knows the dock by this name.
        namespace: "dock",
        layer: Layer::Top,
        anchor: Anchor::BOTTOM,
        width: 0,
        height: 0,
        margin_bottom: MARGIN,
        // Windows go behind it; the engine takes it away when they do.
        exclusive_zone: 0,
        keyboard: KeyboardInteractivity::None,
    };
    host::run_everywhere(surface, Dock::new)
}
