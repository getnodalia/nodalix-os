// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodalix's dock: the pinned and the open applications at the bottom of the screen. A
//! program of its own on the layer-shell protocol, like the bar; the engine hides it when a
//! window needs the room.

mod menu;
mod model;
mod pins;
mod preferences;
mod trash;
mod view;
mod wave;

use std::{collections::HashMap, path::PathBuf};

use nodalia_theme::Palette;
use nodalix_shell::{
    apps::{self, Entry},
    host::{self, App, Screen, Shape, Surface},
    icons, theme,
    toolkit::{
        reexports::{
            calloop::{
                LoopHandle,
                channel::{self, Event},
                timer::{TimeoutAction, Timer},
            },
            client::{QueueHandle, globals::GlobalList, protocol::wl_seat},
        },
        shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer},
    },
    watch::Watch,
    windows::{HasWindows, Windows},
};

use crate::{
    model::{Action, Item},
    view::{Artwork, Click, View},
};

/// The room between the dock and the edge of the screen.
const MARGIN: i32 = 8;

type Host = host::Host<Dock>;

struct Dock {
    apps: Vec<Entry>,
    data_dirs: Vec<PathBuf>,
    themes: Vec<String>,
    scope: u32,
    pins: Vec<String>,
    windows: Windows,
    /// What is kept for the dock of each screen: its open menu and its pictures.
    views: HashMap<Screen, View>,
    /// The screen whose dock is being drawn or measured.
    screen: Screen,
    /// Kept so that it is stopped with the dock.
    _watching: Option<Watch>,
    pin_events: Option<channel::Channel<()>>,
    settings_watch: Option<Watch>,
    trash: trash::Monitor,
    preferences: preferences::Preferences,
}

impl Dock {
    fn new(globals: &GlobalList, queue: &QueueHandle<Host>) -> Self {
        let data_dirs = apps::data_dirs(|name| std::env::var(name).ok());
        let language = ["LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()))
            .unwrap_or_default();
        // The widgets process selects the workspace's dock concurrently.
        // Queue changes while scanning icons and reading the initial list.
        let (watching, pin_events) = pins::watch().unzip();
        let apps = apps::scan(&data_dirs, &language);
        let themes = icons::themes(theme::icon_theme(), &data_dirs);
        let (scope, pins) = pins::snapshot();
        Self {
            apps,
            themes,
            data_dirs,
            scope,
            pins,
            trash: trash::Monitor::default(),
            windows: Windows::bind(globals, queue),
            views: HashMap::new(),
            screen: 0,
            _watching: watching,
            pin_events,
            settings_watch: None,
            preferences: preferences::Preferences::read(),
        }
    }

    fn refresh_pins(host: &mut Host) {
        let (scope, pins) = pins::snapshot();
        if scope == host.app.scope && pins == host.app.pins {
            return;
        }
        if scope != host.app.scope {
            host.app.views.clear();
        }
        host.app.scope = scope;
        host.app.pins = pins;
        host.redraw();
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
    const APP_ICONS: bool = true;

    fn icons_changed(&mut self) {
        let themes = icons::themes(theme::icon_theme(), &self.data_dirs);
        self.themes = themes;
        for view in self.views.values_mut() {
            view.refresh_icons();
        }
    }

    fn turn_to(&mut self, screen: Screen) {
        self.screen = screen;
    }

    fn available(&mut self, screen: Screen, width: u32) {
        let view = self.views.entry(screen).or_default();
        view.width = Some(width);
        view.preferences = self.preferences;
    }

    fn forget(&mut self, screen: Screen) {
        self.views.remove(&screen);
    }

    fn ui(&mut self, ui: &mut egui::Ui, palette: &Palette, seat: Option<&wl_seat::WlSeat>) -> bool {
        let windows = self.windows.list();
        let items = model::items(&self.pins, &self.apps, &windows);
        let (apps, data_dirs, themes) = (&self.apps, &self.data_dirs, &self.themes);
        let mut draw = |art: Artwork<'_>, side: u32| {
            let item = match art {
                Artwork::App(item) => item,
                Artwork::System(name) => {
                    let file = icons::system(name, data_dirs, themes)?;
                    return icons::render(&file, side);
                }
            };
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
        view.preferences = self.preferences;
        view.trash_full = self.trash.full();
        let was_open = view.menu_open();
        let clicked = view.show(ui, palette, &items, &windows, &mut draw);
        let open = view.menu_open();
        match clicked {
            Some(Click::Item(index)) => {
                let Some(item) = items.get(index) else {
                    return true;
                };
                match model::press(item, &windows, self.preferences.primary) {
                    Action::Launch(entry) => self.start(entry),
                    Action::Activate(id) => {
                        if let Some(seat) = seat {
                            self.windows.activate(id, seat);
                        }
                    }
                    Action::Minimize(id) => self.windows.minimize(id),
                    Action::Nothing => {}
                }
            }
            Some(Click::Window(id)) => {
                if let Some(seat) = seat {
                    self.windows.activate(id, seat);
                }
            }
            Some(Click::NewWindow(index)) => {
                if let Some(entry) = items.get(index).and_then(|item| item.entry) {
                    self.start(entry);
                }
            }
            Some(Click::Move(from, to)) => {
                if let Some(after) = model::moved(&self.pins, &items, from, to)
                    && pins::write(self.scope, &after)
                {
                    self.pins = after;
                    ui.ctx().request_repaint();
                }
            }
            Some(Click::Pin(index)) => {
                if let Some(item) = items.get(index) {
                    let after = model::toggled(&self.pins, &item.id);
                    if pins::write(self.scope, &after) {
                        self.pins = after;
                    }
                    ui.ctx().request_repaint();
                }
            }
            Some(Click::Trash) => {
                nodalix_shell::launch(&["nodalix-archivador".into(), "trash:///".into()])
            }
            Some(Click::AskEmpty) if self.trash.full() => nodalix_shell::launch(&[
                "nodalix-archivador".into(),
                "--confirm-empty-trash".into(),
            ]),
            Some(Click::AskEmpty) => {}
            Some(Click::Apps) => nodalix_shell::open_view_with("nodalix-launcher", &["--grid"]),
            None => {}
        }
        // Commit the menu and its hit region together on the next painted frame.
        if was_open != open {
            ui.ctx().request_repaint();
        }
        true
    }

    fn shape(&self) -> Option<Shape> {
        let items = self.items();
        let layout = self
            .views
            .get(&self.screen)
            .map_or_else(
                || {
                    view::Layout::new(
                        &items,
                        800,
                        0,
                        self.preferences.icon_size,
                        self.preferences.trash,
                    )
                },
                |view| view.layout(&items),
            )
            .surface(&items);
        let painted = self
            .views
            .get(&self.screen)
            .and_then(View::painted)
            .unwrap_or(layout);
        let pill = painted.pill();
        let (left, width) = (pill.left() as i32, pill.width().round() as i32);
        Some(Shape {
            size: layout.size(),
            body: [left, pill.top() as i32, width, pill.height() as i32],
            extra: painted.menu_input(),
        })
    }

    fn watch(&mut self, handle: &LoopHandle<'static, Host>) {
        // All outputs share one worker. Only changes wake the graphical loop.
        let (sender, changes) = channel::channel();
        match handle.insert_source(changes, |event, (), host: &mut Host| {
            if let Event::Msg(update) = event
                && host.app.trash.apply(update)
            {
                host.redraw();
            }
        }) {
            Ok(_) => self.trash.start(self.preferences.trash, move |update| {
                sender.send(update).is_ok()
            }),
            Err(error) => tracing::warn!(%error, "trash is not watched"),
        }
        if let Some((watch, channel)) = nodalix_shell::watch::mapped(
            "gsettings",
            &preferences::MONITOR,
            preferences::Change::monitor,
        ) {
            match handle.insert_source(channel, |event, (), host: &mut Host| {
                if let Event::Msg(change) = event {
                    let before = host.app.preferences;
                    host.app.preferences.apply(change);
                    if host.app.preferences.trash != before.trash {
                        host.app.trash.set_visible(host.app.preferences.trash);
                    }
                    if host.app.preferences != before {
                        host.redraw();
                    }
                }
            }) {
                Ok(_) => self.settings_watch = Some(watch),
                Err(error) => tracing::warn!(%error, "dock preferences are not watched"),
            }
        }
        // dconf watch is a child process with no subscription-ready event.
        // Reconcile once after startup to cover its DBus registration gap.
        let once = Timer::from_duration(std::time::Duration::from_millis(500));
        if let Err(error) = handle.insert_source(once, |_, _, host| {
            Self::refresh_pins(host);
            TimeoutAction::Drop
        }) {
            tracing::warn!(%error, "could not recheck the initial dock");
        }
        let Some(channel) = self.pin_events.take() else {
            return;
        };
        if let Err(error) = handle.insert_source(channel, |event, (), host| {
            if let Event::Msg(()) = event {
                Self::refresh_pins(host);
            }
        }) {
            tracing::warn!(%error, "the pins are not watched");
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
