// SPDX-License-Identifier: GPL-3.0-or-later
//! The dock's per-output window chooser. Only the visible page needs titles.
use std::{cell::Cell, rc::Rc};

use egui::{Rect, Ui, UiBuilder, pos2, vec2};
use nodalia_theme::{Palette, Rgba};
use nodalix_shell::{theme, windows::Window};
use nodui_core::{
    geometry::{Point, Rect as Bounds, Size},
    reactive::Signal,
    scene::{Color, Stroke, TextStyle},
    view::{
        Align, FrameStyle, View, canvas, column_with, enabled, frame, menu_item, row_with, sized,
        stack, styled_text,
    },
};
use nodui_egui::Host;

use crate::{model::Item, view::Click};

const PAGE: usize = 5;
const ROW: f32 = 32.0;
const INSET: f32 = 5.0;
const GAP: f32 = 8.0;

#[derive(Clone, Copy, PartialEq)]
pub struct Popup {
    pub index: usize,
    pub rect: Rect,
    pub page: usize,
    pages: usize,
    rows: usize,
}

impl Popup {
    pub fn new(item: &Item, index: usize, page: usize, center: f32, width: f32) -> Self {
        let pages = item.windows.len().div_ceil(PAGE).max(1);
        let page = page.min(pages - 1);
        let rows = (item.windows.len() - page * PAGE).min(PAGE);
        let count = rows + usize::from(pages > 1) + usize::from(item.entry.is_some());
        let w = if rows == 0 { 154.0_f32 } else { 284.0 }.min((width - 4.0).max(1.0));
        let x = (center - w / 2.0)
            .round()
            .clamp(2.0, (width - w - 2.0).max(2.0));
        Self {
            index,
            page,
            pages,
            rows,
            rect: Rect::from_min_size(pos2(x, 2.0), vec2(w, ROW * count as f32 + 2.0 * INSET)),
        }
    }

    pub fn trash(index: usize, center: f32, width: f32) -> Self {
        let w = 188.0_f32.min((width - 4.0).max(1.0));
        let x = (center - w / 2.0)
            .round()
            .clamp(2.0, (width - w - 2.0).max(2.0));
        Self {
            index,
            page: 0,
            pages: 1,
            rows: 2,
            rect: Rect::from_min_size(pos2(x, 2.0), vec2(w, 2.0 * (ROW + INSET))),
        }
    }

    pub fn room(self) -> f32 {
        self.rect.bottom() + GAP
    }

    /// The bridge down to the icon belongs to the dock. The desktop on either
    /// side remains clickable, even if the pointer has just opened the menu.
    pub fn input(self) -> [i32; 4] {
        [
            self.rect.left() as i32,
            self.rect.top() as i32,
            self.rect.width() as i32,
            (self.room() - self.rect.top()) as i32,
        ]
    }

    #[cfg(test)]
    pub fn row(self, n: usize) -> Rect {
        let inside = self.rect.shrink(INSET);
        Rect::from_min_size(
            inside.min + vec2(0.0, n as f32 * ROW),
            vec2(inside.width(), ROW),
        )
    }

    fn visible(self, item: &Item) -> &[u32] {
        let start = self.page * PAGE;
        &item.windows[start..start + self.rows]
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Ink {
    text: Color,
    secondary: Color,
    accent: Color,
    hover: Color,
    border: Color,
}

impl From<&Palette> for Ink {
    fn from(p: &Palette) -> Self {
        let rgba = |c: Rgba| Color::rgba(c.r, c.g, c.b, c.a);
        Self {
            text: rgba(p.text_primary),
            secondary: rgba(p.text_secondary),
            accent: rgba(p.accent_default),
            hover: rgba(p.control_bg_hover),
            border: rgba(p.border_default),
        }
    }
}

#[derive(Clone, Copy)]
enum Action {
    Click(Click),
    Page(usize),
}

struct Controls {
    ink: Signal<Ink>,
    event: Rc<Cell<Option<Action>>>,
}

impl Controls {
    fn item(&self, label: Signal<String>, action: Action, contents: View) -> View {
        let ink = self.ink.clone();
        let event = self.event.clone();
        menu_item(
            label,
            move || event.set(Some(action)),
            |state| {
                frame(
                    Point::ZERO,
                    move || FrameStyle {
                        radius: 9.0,
                        fill: if state.pressed.get() || state.hovered.get() {
                            ink.get().hover
                        } else {
                            Color::TRANSPARENT
                        },
                        ..FrameStyle::default()
                    },
                    contents,
                )
            },
        )
    }

    fn text(&self, label: Signal<String>, align: Align) -> View {
        let ink = self.ink.clone();
        let text = styled_text(label, TextStyle::new(13.).one_line(), move || {
            ink.get().text
        });
        stack(align, [text]).flex(1.)
    }

    fn command(&self, label: &str, action: Click) -> View {
        let name = Signal::new(label.to_owned());
        let text = self.text(name.clone(), Align::Center);
        self.item(
            name,
            Action::Click(action),
            row_with(0., Align::Center, [text]),
        )
    }

    fn window(&self, title: &Title) -> View {
        let ink = self.ink.clone();
        let active = title.active.clone();
        let mark = canvas("Ventana activa", Size::new(18., ROW), move |p, size| {
            if active.get() {
                let origin = Point::new(size.width * 0.5 - 3., size.height * 0.5 - 3.);
                p.fill(
                    Bounds::from_size(origin, Size::new(6., 6.)),
                    3.,
                    ink.get().accent,
                );
            }
        });
        let name = self.text(title.name.clone(), Align::Start);
        let right = sized(Some(8.), None, nodui_core::view::empty());
        self.item(
            title.name.clone(),
            Action::Click(Click::Window(title.id)),
            row_with(0., Align::Center, [mark, name, right]),
        )
    }

    fn pages(&self, popup: Popup) -> View {
        let arrow = |next: bool| {
            let ink = self.ink.clone();
            let label = if next {
                "Página siguiente"
            } else {
                "Página anterior"
            };
            let target = if next {
                popup.page + 1
            } else {
                popup.page.saturating_sub(1)
            };
            let draw = canvas(label, Size::ZERO, move |p, size| {
                let x = size.width / 2.;
                let y = size.height / 2.;
                let dx = if next { 2. } else { -2. };
                p.line(
                    [
                        Point::new(x - dx, y - 4.),
                        Point::new(x + dx, y),
                        Point::new(x - dx, y + 4.),
                    ],
                    Stroke {
                        color: ink.get().text,
                        width: 1.6,
                    },
                );
            });
            let button = self.item(Signal::new(label.to_owned()), Action::Page(target), draw);
            let available = target != popup.page && target < popup.pages;
            sized(Some(36.), Some(ROW), enabled(available, button))
        };
        let ink = self.ink.clone();
        let count = Signal::new(format!("{} / {}", popup.page + 1, popup.pages));
        let text = styled_text(count, TextStyle::new(12.).one_line(), move || {
            ink.get().secondary
        });
        row_with(
            0.,
            Align::Center,
            [
                arrow(false),
                stack(Align::Center, [text]).flex(1.),
                arrow(true),
            ],
        )
    }
}

struct Title {
    id: u32,
    name: Signal<String>,
    active: Signal<bool>,
}

impl Title {
    fn update(&self, w: &Window) {
        let name = w.display_name();
        if self.name.with(|old| old != name) {
            self.name.set(name.to_owned());
        }
        self.active.set(w.active);
    }
}

/// Keep one NodUI host only while the menu is open. Geometry and action
/// identity are part of the key: a release must never reach a replacement.
pub struct Panel {
    popup: Popup,
    app: Option<(String, Option<bool>)>,
    full: bool,
    titles: Vec<Title>,
    controls: Controls,
    host: Host,
}

impl Panel {
    fn matches(&self, popup: Popup, app: Option<&Item>, full: bool) -> bool {
        if self.popup != popup {
            return false;
        }
        match (&self.app, app) {
            (None, None) => self.full == full,
            (Some((id, pin)), Some(item)) => {
                *id == item.id
                    && *pin == item.entry.map(|_| item.pinned)
                    && self
                        .titles
                        .iter()
                        .map(|t| t.id)
                        .eq(popup.visible(item).iter().copied())
            }
            _ => false,
        }
    }

    fn new(popup: Popup, app: Option<&Item>, full: bool, palette: &Palette) -> Self {
        let controls = Controls {
            ink: Signal::new(Ink::from(palette)),
            event: Rc::new(Cell::new(None)),
        };
        let mut rows = Vec::new();
        let mut titles = Vec::new();
        if let Some(item) = app {
            for &id in popup.visible(item) {
                let title = Title {
                    id,
                    name: Signal::new(String::new()),
                    active: Signal::new(false),
                };
                rows.push(controls.window(&title));
                titles.push(title);
            }
            if popup.pages > 1 {
                rows.push(controls.pages(popup));
            }
            if item.entry.is_some() {
                let text = if item.pinned {
                    "Quitar del dock"
                } else {
                    "Fijar en el dock"
                };
                let pin = controls.command(text, Click::Pin(popup.index));
                if titles.is_empty() {
                    rows.push(pin);
                } else {
                    let colors = controls.ink.clone();
                    let line = canvas("Separador", Size::ZERO, move |p, size| {
                        p.fill(
                            Bounds::new(8., 0., (size.width - 8.).max(8.), 1.),
                            0.,
                            colors.get().border,
                        );
                    });
                    rows.push(stack(Align::Stretch, [line, pin]));
                }
            }
        } else {
            rows.push(controls.command("Abrir papelera", Click::Trash));
            rows.push(enabled(
                full,
                controls.command("Vaciar papelera…", Click::AskEmpty),
            ));
        }
        let rows = rows.into_iter().map(|child| sized(None, Some(ROW), child));
        let host = Host::new(column_with(0., Align::Stretch, rows));
        Self {
            popup,
            app: app.map(|i| (i.id.clone(), i.entry.map(|_| i.pinned))),
            full,
            titles,
            controls,
            host,
        }
    }

    #[cfg(test)]
    pub fn host(&self) -> &Host {
        &self.host
    }
}

impl Popup {
    pub fn show(
        self,
        ui: &mut Ui,
        palette: &Palette,
        app: Option<&Item>,
        windows: &[Window],
        full: bool,
        panel: &mut Option<Panel>,
    ) -> (Option<Click>, usize) {
        ui.painter().add(theme::material(
            ui.ctx(),
            self.rect,
            14,
            palette.surface_raised,
            theme::Finish::Notice,
            1.0,
        ));
        if !panel.as_ref().is_some_and(|p| p.matches(self, app, full)) {
            *panel = None;
        }
        let retained = panel.get_or_insert_with(|| Panel::new(self, app, full, palette));
        retained.controls.ink.set(Ink::from(palette));
        for title in &retained.titles {
            let Some(window) = windows.iter().find(|win| win.id == title.id) else {
                // Invalidate any held press if the snapshot is incomplete.
                *panel = None;
                return (None, self.page);
            };
            title.update(window);
        }
        let area = self.rect.shrink(INSET);
        let mut child = ui.new_child(UiBuilder::new().id_salt("dock-menu").max_rect(area));
        child.set_clip_rect(ui.clip_rect().intersect(area));
        retained.host.show(&mut child, area.size());
        match retained.controls.event.take() {
            Some(Action::Click(action)) => (Some(action), self.page),
            Some(Action::Page(next)) => {
                ui.ctx().request_repaint();
                (None, next)
            }
            None => (None, self.page),
        }
    }
}
