// SPDX-License-Identifier: GPL-3.0-or-later
//! Retained NodUI controls for the launcher's two views and the file picker.

use egui::{Key, Modifiers, Rect, Ui, UiBuilder};
use nodalia_theme::{Palette, Rgba};
use nodui_core::{
    field::{FieldColors, TextField},
    geometry::Point,
    reactive::Signal,
    scene::{Color, TextStyle},
    view::{Align, FrameStyle, button, frame, row_with, stack, styled_text},
};
use nodui_egui::Host;
use std::rc::Rc;

fn color(c: Rgba) -> Color {
    Color::rgba(c.r, c.g, c.b, c.a)
}

fn panel(ui: &mut Ui, area: Rect, name: &'static str) -> Ui {
    let mut child = ui.new_child(UiBuilder::new().id_salt(name).max_rect(area));
    child.set_clip_rect(area.intersect(ui.clip_rect()));
    child
}

/// The process opens in one mode only. Keep the editor (selection, undo and
/// horizontal scroll) alive when the results change or a filter is pressed.
pub struct Editor {
    host: Host,
    text: Signal<String>,
    hint: Signal<Rc<str>>,
    colors: Signal<FieldColors>,
}

impl Editor {
    pub fn new(query: &str, hint: &'static str, size: f32) -> Self {
        let text = Signal::new(query.to_owned());
        let colors = Signal::new(FieldColors::default());
        let hint = Signal::new(Rc::<str>::from(hint));
        let field = TextField::new(text.clone())
            .label(hint.clone())
            .hint(hint.clone())
            .limit(1024)
            .style(TextStyle::new(size))
            .colors(colors.clone())
            .view();
        Self {
            host: Host::new(field),
            text,
            hint,
            colors,
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        p: &Palette,
        query: &mut String,
        hint: &str,
    ) -> bool {
        if self.hint.with(|s| &**s != hint) {
            self.hint.set(hint.into());
        }
        if self.text.with(|value| value != query) {
            self.text.set(query.clone());
        }
        let accent = color(p.accent_default);
        self.colors.set(FieldColors {
            text: color(p.text_primary),
            hint: color(p.text_secondary),
            caret: accent,
            selection: Color { a: 65, ..accent },
        });
        // In NodUI 0.4.0 the focus order contains only laid-out widgets,
        // and keys arrive before focus synchronisation. Lay out once off
        // screen, then acquire focus before dispatching any queued text.
        if self.host.core().focus().is_none() && ui.input(|i| i.focused) {
            // A key can bubble to the root even when the editor has no
            // caret yet. Only the visible field may see the input batch.
            let events = ui.input_mut(|i| std::mem::take(&mut i.events));
            let mut sizing = panel(ui, area, "query-layout");
            sizing.set_clip_rect(Rect::NOTHING);
            self.host.show(&mut sizing, area.size());
            if !events.is_empty() {
                let mut focus = panel(ui, area, "query-focus");
                focus.set_clip_rect(Rect::NOTHING);
                let id = focus.next_auto_id();
                focus.memory_mut(|m| m.request_focus(id));
                self.host.show(&mut focus, area.size());
            }
            ui.input_mut(|i| i.events = events);
        }
        let mut field = panel(ui, area, "launcher-query");
        let id = field.next_auto_id();
        field.memory_mut(|m| m.request_focus(id));
        self.host.show(&mut field, area.size());
        self.text.with(|value| {
            if value == query {
                return false;
            }
            query.clone_from(value);
            true
        })
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug)]
pub enum Scope {
    #[default]
    All,
    Apps,
    Files,
    Windows,
}

const FILTERS: [(Scope, &str, Key); 4] = [
    (Scope::All, "Todo", Key::Num1),
    (Scope::Apps, "Aplicaciones", Key::Num2),
    (Scope::Files, "Archivos", Key::Num3),
    (Scope::Windows, "Ventanas", Key::Num4),
];

#[derive(Clone, Copy, PartialEq)]
struct Ink {
    text: Color,
    active: Color,
    background: Color,
    hover: Color,
    pressed: Color,
}

impl From<&Palette> for Ink {
    fn from(p: &Palette) -> Self {
        Self {
            text: color(p.text_secondary),
            active: color(p.accent_default),
            background: color(p.accent_subtle),
            hover: color(p.control_bg_hover),
            pressed: color(p.control_bg_pressed),
        }
    }
}

pub struct Filters {
    host: Host,
    selected: Signal<Scope>,
    ink: Signal<Ink>,
    layout: (bool, bool),
}

impl Filters {
    pub fn fits(&self, windows: bool, compact: bool) -> bool {
        self.layout == (windows, compact)
    }

    pub fn new(p: &Palette, windows: bool, compact: bool, scope: Scope) -> Self {
        let ink = Signal::new(Ink::from(p));
        let selected = Signal::new(scope);
        let buttons = FILTERS
            .into_iter()
            .filter(move |(scope, _, _)| windows || *scope != Scope::Windows)
            .map(|(scope, label, _)| {
                let label = if compact && scope == Scope::Apps {
                    "Apps"
                } else {
                    label
                };
                let choose = selected.clone();
                let current = selected.clone();
                let highlight = selected.clone();
                let fg = ink.clone();
                let bg = ink.clone();
                button(
                    label,
                    move || choose.set(scope),
                    move |state| {
                        let text = styled_text(
                            label,
                            TextStyle::new(if compact { 11.5 } else { 13.0 }).one_line(),
                            move || {
                                let c = fg.get();
                                if current.get() == scope {
                                    c.active
                                } else {
                                    c.text
                                }
                            },
                        );
                        frame(
                            Point::ZERO,
                            move || {
                                let c = bg.get();
                                FrameStyle {
                                    fill: if state.pressed.get() {
                                        c.pressed
                                    } else if highlight.get() == scope {
                                        c.background
                                    } else if state.hovered.get() {
                                        c.hover
                                    } else {
                                        Color::default()
                                    },
                                    radius: 9.0,
                                    ..Default::default()
                                }
                            },
                            row_with(0.0, Align::Center, [stack(Align::Center, [text]).flex(1.0)]),
                        )
                    },
                )
                .flex(1.0)
            });
        Self {
            host: Host::new(row_with(3.0, Align::Stretch, buttons)),
            selected,
            ink,
            layout: (windows, compact),
        }
    }

    pub fn show(&mut self, ui: &mut Ui, area: Rect, p: &Palette) -> Scope {
        self.ink.set(Ink::from(p));
        for (scope, _, key) in FILTERS {
            if (self.layout.0 || scope != Scope::Windows)
                && ui.input_mut(|i| i.consume_key(Modifiers::CTRL, key))
            {
                self.selected.set(scope);
            }
        }
        let mut row = panel(ui, area, "launcher-filters");
        self.host.show(&mut row, area.size());
        self.selected.get()
    }
}
