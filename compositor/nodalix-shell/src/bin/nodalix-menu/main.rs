// SPDX-License-Identifier: GPL-3.0-or-later
//! A menu of the bar: it opens over the windows from its title and leaves once it is done with.
//! The bar starts it, saying which title and where the first one stands.

mod view;

use nodalia_theme::Palette;
use nodalix_shell::{
    apps::{self, Entry},
    host::{self, App, Surface},
    menu::{self, Node},
    menu_bus,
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
    windows::{HasWindows, Window, Windows},
};

use crate::view::{Outcome, View};

type Host = host::Host<Menu>;

struct Menu {
    view: View,
    windows: Windows,
    apps: Vec<Entry>,
    /// The program's own menus, as the reader sends them.
    tree: Vec<Node>,
    bus: Option<zbus::blocking::Connection>,
}

impl Menu {
    fn new(globals: &GlobalList, queue: &QueueHandle<Host>, open: usize, left: f32) -> Self {
        let bus = menu_bus::available()
            .then(zbus::blocking::Connection::session)
            .and_then(|bus| {
                bus.inspect_err(|error| tracing::warn!(%error, "no menus of the program's own"))
                    .ok()
            });
        Self {
            view: View::new(open, left),
            windows: Windows::bind(globals, queue),
            apps: apps::scan(
                &apps::data_dirs(|name| std::env::var(name).ok()),
                &apps::language(),
            ),
            tree: Vec::new(),
            bus,
        }
    }

    fn entry(&self, window: &Window) -> Option<&Entry> {
        apps::of_window(&self.apps, &window.app_id).map(|at| &self.apps[at])
    }

    /// Does what an item of the menu stands for.
    fn press(&self, window: &Window, key: &str) {
        match key {
            menu::NEW_WINDOW => {
                if let Some(entry) = self.entry(window) {
                    nodalix_shell::launch(&entry.exec);
                }
            }
            menu::FULLSCREEN => self.windows.fullscreen(window.id, !window.fullscreen),
            menu::CLOSE => self.windows.close(window.id),
            menu::QUIT => {
                for other in self.windows.list() {
                    if other.app_id == window.app_id {
                        self.windows.close(other.id);
                    }
                }
            }
            key => {
                if let Some(bus) = &self.bus
                    && let Err(error) = menu_bus::activate(bus, key)
                {
                    tracing::warn!(%error, "the item was not pressed");
                }
            }
        }
    }
}

impl HasWindows for Menu {
    fn windows(&mut self) -> &mut Windows {
        &mut self.windows
    }
}

impl App for Menu {
    const LASTS: bool = false;

    fn ui(&mut self, ui: &mut egui::Ui, palette: &Palette, _: Option<&wl_seat::WlSeat>) -> bool {
        // The window in use keeps being so while the menu has the keyboard.
        let Some(window) = self.windows.list().into_iter().find(|window| window.active) else {
            // It may not be known yet; with none at all a press closes this.
            return !ui
                .input(|input| input.pointer.any_click() || input.key_pressed(egui::Key::Escape));
        };
        let entry = self.entry(&window);
        let name = entry.map_or_else(|| window.name_of_program(), |app| app.name.clone());
        let menus = menu::bar(&name, self.tree.clone(), entry.is_some());
        match self.view.show(ui, palette, &menus) {
            Outcome::Stay => true,
            Outcome::Close => false,
            Outcome::Activate(key) => {
                self.press(&window, &key);
                false
            }
        }
    }

    fn watch(&mut self, handle: &LoopHandle<'static, Host>) {
        let Some(bus) = self.bus.clone() else {
            return;
        };
        let (sender, heard) = channel::channel::<String>();
        let added = handle.insert_source(heard, |event, (), host: &mut Host| {
            if let Event::Msg(told) = event
                && let Some((_, tree)) = menu::parse(&told)
            {
                host.app.tree = tree;
                host.redraw();
            }
        });
        if let Err(error) = added {
            return tracing::warn!(%error, "no menus of the program's own");
        }
        menu_bus::listen(bus.clone(), move |tree| sender.send(tree).is_ok());
        // Some programs fill their menus only when asked to.
        std::thread::spawn(move || {
            if let Err(error) = menu_bus::ask(&bus) {
                tracing::warn!(%error, "the menu reader did not answer");
            }
        });
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let filter =
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let mut arguments = std::env::args().skip(1);
    let open = arguments.next().and_then(|value| value.parse().ok());
    let left = arguments.next().and_then(|value| value.parse().ok());
    let surface = Surface {
        namespace: "menu",
        layer: Layer::Overlay,
        anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
        width: 0,
        height: 0,
        margin_bottom: 0,
        // Over the bar too, to change menus by pointing at their titles.
        exclusive_zone: -1,
        keyboard: KeyboardInteractivity::Exclusive,
    };
    host::run(surface, |globals, queue| {
        Menu::new(globals, queue, open.unwrap_or(0), left.unwrap_or(8.0))
    })?;
    Ok(())
}
