//! Keyboard: key repeat, input sources (layouts), the compose key and the shortcuts.

use std::collections::HashMap;

use ajustes_core::keyboard::{self as kb, Layout};
use gio::prelude::*;
use glib::variant::ToVariant;
use nodalix_nui::theme::Look;
use nodalix_nui::ui::{self, Event, Ui};

use crate::accelerator;
use crate::app::{Cx, Page};
use crate::bg::Bg;
use crate::gs::{self, Gs};
use crate::i18n::tr;
use crate::kit;

const XKB_LIST: &str = "/usr/share/X11/xkb/rules/evdev.lst";
const SOURCES: &str = "org.gnome.desktop.input-sources";

/// The accelerators stored in a key, whether it holds a list or a single string.
fn accelerators(settings: &gio::Settings, key: &str) -> Vec<String> {
    let value = settings.value(key);
    if value.type_().is_array() {
        settings.strv(key).iter().map(|s| s.to_string()).collect()
    } else {
        let one = settings.string(key).to_string();
        if one.is_empty() || one == "disabled" {
            Vec::new()
        } else {
            vec![one]
        }
    }
}

fn store_accelerator(settings: &gio::Settings, key: &str, accelerator: Option<&str>) {
    if settings.value(key).type_().is_array() {
        let list: Vec<&str> = accelerator.into_iter().collect();
        let _ = settings.set_strv(key, list);
    } else {
        let _ = settings.set_string(key, accelerator.unwrap_or(""));
    }
}

fn labels_of(accelerators: &[String]) -> Vec<String> {
    accelerators
        .iter()
        .filter_map(|a| accelerator::label(a))
        .collect()
}

/// A shortcut the system has.
struct Binding {
    group: &'static str,
    title: &'static str,
    key: &'static str,
    settings: gio::Settings,
}

fn bindings() -> Vec<Binding> {
    let mut opened: HashMap<&str, Option<Gs>> = HashMap::new();
    let mut found = Vec::new();
    for s in kb::shortcuts() {
        let g = opened.entry(s.schema).or_insert_with(|| gs::open(s.schema));
        if let Some(g) = g.as_ref().filter(|g| g.has(s.key)) {
            found.push(Binding {
                group: s.group,
                title: s.title,
                key: s.key,
                settings: g.settings().clone(),
            });
        }
    }
    found
}

/// The shortcut being read.
struct Capture {
    index: usize,
    /// The Super key is down.
    logo: bool,
    /// The button that was pressed, so a click elsewhere gives up.
    button: ui::Rect,
}

pub struct Keyboard {
    keyboard: Option<Gs>,
    sources: Option<Gs>,
    layouts: Vec<Layout>,
    add_layout: usize,
    add_variant: usize,
    bindings: Vec<Binding>,
    capture: Option<Capture>,
    bg: Bg,
}

impl Keyboard {
    pub fn new(bg: &Bg) -> Self {
        let sources = gs::open(SOURCES);
        let layouts = if sources.as_ref().is_some_and(|g| g.has("sources")) {
            std::fs::read_to_string(XKB_LIST)
                .map(|t| kb::parse_layouts(&t))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        Self {
            keyboard: gs::open("org.gnome.desktop.peripherals.keyboard"),
            sources,
            layouts,
            add_layout: 0,
            add_variant: 0,
            bindings: bindings(),
            capture: None,
            bg: bg.clone(),
        }
    }

    /// Reads the keys pressed while a shortcut is being set.
    fn read_keys(&mut self, ctx: &ui::Context) {
        let Some(capture) = &mut self.capture else {
            return;
        };
        let (events, held) = ctx.input_mut(|i| {
            let held = i.modifiers;
            let (keys, rest): (Vec<Event>, Vec<Event>) = i.events.drain(..).partition(|e| {
                matches!(
                    e,
                    Event::Key { .. } | Event::Copy | Event::Cut | Event::Paste(_) | Event::Text(_)
                )
            });
            i.events = rest;
            (keys, held)
        });
        let index = capture.index;
        let Some(binding) = self.bindings.get(index) else {
            self.capture = None;
            return;
        };
        for event in &events {
            let Some((mods, key)) = accelerator::pressed(event, held, &mut capture.logo) else {
                continue;
            };
            if mods.none() && key == "Escape" {
                self.capture = None;
                return;
            }
            if mods.none() && key == "BackSpace" {
                store_accelerator(&binding.settings, binding.key, None);
                self.capture = None;
                return;
            }
            if mods.none() && !accelerator::stands_alone(&key) {
                self.bg
                    .toast(tr("Use Ctrl, Alt, Shift or Super with another key"));
                continue;
            }
            let chosen = accelerator::name(mods, &key);
            let taken: Vec<(&'static str, Vec<String>)> = self
                .bindings
                .iter()
                .map(|b| {
                    let keys = accelerators(&b.settings, b.key);
                    (
                        b.title,
                        keys.iter().map(|k| accelerator::canonical(k)).collect(),
                    )
                })
                .collect();
            if let Some(other) = kb::conflict(&taken, index, &chosen) {
                self.bg
                    .toast(format!("{} {}", tr("Already used by"), tr(other)));
                continue;
            }
            store_accelerator(&binding.settings, binding.key, Some(&chosen));
            self.capture = None;
            return;
        }
    }

    fn typing(&self, ui: &mut Ui, look: &Look) {
        let Some(g) = &self.keyboard else {
            return;
        };
        gs::group(
            ui,
            look,
            tr("Typing"),
            vec![
                g.switch(
                    "repeat",
                    tr("Repeat keys"),
                    tr("Hold a key to type it again"),
                ),
                g.spin(
                    "delay",
                    tr("Delay before repeating (ms)"),
                    (100.0, 2000.0, 50.0),
                ),
                g.spin(
                    "repeat-interval",
                    tr("Time between repeats (ms)"),
                    (10.0, 300.0, 5.0),
                ),
                g.switch("remember-numlock-state", tr("Remember Num Lock"), ""),
            ],
        );
    }

    /// The layouts in use, in order, with a way to move, remove and add.
    fn input_sources(&mut self, ui: &mut Ui, look: &Look) {
        let Some(g) = self.sources.as_ref().filter(|g| g.has("sources")) else {
            return;
        };
        let settings = g.settings();
        let mut sources = settings.get::<Vec<(String, String)>>("sources");
        let writable = settings.is_writable("sources");
        let layouts = &self.layouts;
        let (mut layout, mut variant) = (self.add_layout, self.add_variant);
        let mut change = None;
        kit::group(
            ui,
            look,
            tr("Input sources"),
            tr("The first one is used when you sign in; switch with Super+Space"),
            |rows| {
                for (i, (kind, id)) in sources.iter().enumerate() {
                    let title = if kind == "xkb" {
                        kb::describe(layouts, id)
                    } else {
                        id.clone()
                    };
                    let note = if i == 0 { tr("In use first") } else { "" };
                    rows.row("text-box", &title, note, |ui| {
                        ui.add_enabled_ui(writable, |ui| {
                            if sources.len() > 1 {
                                let name = format!("{}: {title}", tr("Remove"));
                                if kit::icon_button(ui, look, "delete", &name).clicked() {
                                    change = Some((i, false));
                                }
                            }
                            if i > 0 {
                                let name = format!("{}: {title}", tr("Move up"));
                                if kit::icon_button(ui, look, "arrow-up", &name).clicked() {
                                    change = Some((i, true));
                                }
                            }
                        });
                    });
                }
                if layouts.is_empty() || !writable {
                    return;
                }
                let names: Vec<&str> = layouts.iter().map(|l| l.name.as_str()).collect();
                rows.row("plus", tr("Add a layout"), "", |ui| {
                    if let Some(at) = kit::pick(
                        ui,
                        look,
                        "add-layout",
                        tr("Add a layout"),
                        &names,
                        Some(layout),
                        280.0,
                    ) {
                        layout = at;
                        variant = 0;
                    }
                });
                let mut variants = vec![tr("Standard")];
                if let Some(l) = layouts.get(layout) {
                    variants.extend(l.variants.iter().map(|v| v.name.as_str()));
                }
                rows.row("", tr("Variant"), "", |ui| {
                    if kit::primary(ui, look, tr("Add")).clicked() {
                        change = Some((usize::MAX, false));
                    }
                    if let Some(at) = kit::pick(
                        ui,
                        look,
                        "add-variant",
                        tr("Variant"),
                        &variants,
                        Some(variant),
                        260.0,
                    ) {
                        variant = at;
                    }
                });
            },
        );
        self.add_layout = layout;
        self.add_variant = variant;
        match change {
            Some((usize::MAX, _)) => {
                let Some(l) = self.layouts.get(layout) else {
                    return;
                };
                let code = variant
                    .checked_sub(1)
                    .and_then(|at| l.variants.get(at))
                    .map_or("", |v| v.code.as_str());
                let id = kb::source_id(&l.code, code);
                if sources.iter().any(|(_, existing)| *existing == id) {
                    return;
                }
                sources.push(("xkb".to_owned(), id));
            }
            Some((i, true)) => kb::move_up(&mut sources, i),
            Some((i, false)) if i < sources.len() && sources.len() > 1 => {
                sources.remove(i);
            }
            _ => return,
        }
        let _ = settings.set_value("sources", &sources.to_variant());
    }

    fn compose(&self, ui: &mut Ui, look: &Look) {
        let Some(g) = self.sources.as_ref().filter(|g| g.has("xkb-options")) else {
            return;
        };
        let settings = g.settings();
        let options: Vec<String> = settings
            .strv("xkb-options")
            .iter()
            .map(|s| s.to_string())
            .collect();
        let current = kb::compose_of(&options).unwrap_or("");
        let labels: Vec<&str> = kb::COMPOSE_CHOICES
            .iter()
            .map(|(label, _)| tr(label))
            .collect();
        let selected = kb::COMPOSE_CHOICES
            .iter()
            .position(|(_, option)| *option == current)
            .unwrap_or(0);
        kit::group(ui, look, "", "", |rows| {
            rows.row(
                "text-box",
                tr("Compose key"),
                tr("Hold it and type letters to make accents and symbols"),
                |ui| {
                    ui.add_enabled_ui(settings.is_writable("xkb-options"), |ui| {
                        let picked = kit::pick(
                            ui,
                            look,
                            "compose",
                            tr("Compose key"),
                            &labels,
                            Some(selected),
                            220.0,
                        );
                        if let Some((_, choice)) = picked.and_then(|at| kb::COMPOSE_CHOICES.get(at))
                        {
                            let new = kb::with_compose(&options, choice);
                            let new: Vec<&str> = new.iter().map(String::as_str).collect();
                            let _ = settings.set_strv("xkb-options", new);
                        }
                    });
                },
            );
        });
    }

    fn shortcuts(&mut self, ui: &mut Ui, look: &Look) {
        let mut started = None;
        let capturing = self.capture.as_ref().map(|c| c.index);
        let mut start = 0;
        while start < self.bindings.len() {
            let group = self.bindings[start].group;
            let end = self.bindings[start..]
                .iter()
                .position(|b| b.group != group)
                .map_or(self.bindings.len(), |n| start + n);
            let heading = format!("{} · {}", tr("Shortcuts"), tr(group));
            let bindings = &self.bindings;
            kit::group(ui, look, &heading, "", |rows| {
                for (index, binding) in bindings.iter().enumerate().take(end).skip(start) {
                    let all = labels_of(&accelerators(&binding.settings, binding.key));
                    let words = if capturing == Some(index) {
                        tr("Press a shortcut…").to_owned()
                    } else {
                        all.first()
                            .cloned()
                            .unwrap_or_else(|| tr("Disabled").to_owned())
                    };
                    rows.row("", tr(binding.title), "", |ui| {
                        ui.add_enabled_ui(binding.settings.is_writable(binding.key), |ui| {
                            let pressed = kit::button(ui, look, &words);
                            let name = format!("{}: {words}", tr(binding.title));
                            ui.ctx()
                                .accesskit_node_builder(pressed.id, |node| node.set_label(name));
                            if pressed.clicked() {
                                started = Some(Capture {
                                    index,
                                    logo: false,
                                    button: pressed.rect,
                                });
                            }
                            // The first one is shown; the rest are in the tooltip.
                            if all.len() > 1 {
                                pressed.on_hover_text(all.join(", "));
                            }
                        });
                    });
                }
            });
            start = end;
        }
        if started.is_some() {
            self.capture = started;
        }
    }
}

impl Page for Keyboard {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look = cx.look;
        self.read_keys(ui.ctx());
        // A click anywhere else gives up reading.
        if let Some(capture) = &self.capture {
            let elsewhere = ui.input(|i| {
                i.pointer.any_pressed()
                    && i.pointer
                        .interact_pos()
                        .is_some_and(|at| !capture.button.contains(at))
            });
            if elsewhere {
                self.capture = None;
            }
        }
        self.typing(ui, look);
        self.input_sources(ui, look);
        self.compose(ui, look);
        self.shortcuts(ui, look);
    }

    fn leave(&mut self) {
        self.capture = None;
    }

    fn grabs_keys(&self) -> bool {
        self.capture.is_some()
    }
}
