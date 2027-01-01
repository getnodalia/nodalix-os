// SPDX-License-Identifier: GPL-3.0-or-later
//! What the dock looks like: a pill of icons with a dot under the open ones, and above it
//! the name of the one under the pointer.

#[path = "basket.rs"]
mod basket;
use std::collections::HashMap;

use egui::{
    Align2, Color32, FontId, PointerButton, Rect, Sense, Stroke, TextureHandle, TextureOptions, Ui,
    pos2, vec2,
};
use nodalia_theme::{Palette, for_egui::color};

use crate::{menu::Popup, model::Item, preferences::Primary};
use nodalix_shell::windows::Window;

/// Logical padding around each resting icon. Leave room below for running marks.
const CELL_PADDING: f32 = 12.0;
const HEIGHT_PADDING: f32 = 16.0;
/// Room over the pill for the name of an application.
const LABEL_ROOM: f32 = 40.0;
/// Room beside the pill for a name longer than the icon it belongs to.
const SIDE: f32 = 80.0;
const ZOOM: f32 = 0.19;

fn lifted(area: Rect, strength: f32, held: f32) -> Rect {
    let base = (area.height() - HEIGHT_PADDING)
        .min(area.width() - 10.0)
        .max(1.0);
    let side = (base * (1.0 + ZOOM * strength - 0.085 * held)).min(area.width());
    let up = 8.0 * strength - 2.0 * held;
    // Keep the largest magnified icon below the name chip.
    let center = (area.height() * 0.5 - 2.0 - up).max(side * 0.5 - 6.0);
    Rect::from_center_size(pos2(area.center().x, area.top() + center), vec2(side, side))
}
const PAD: f32 = 6.0;
/// The room the line between pinned and other applications takes.
const BREAK: f32 = 13.0;

/// What the person asked for, on the item at a position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    Item(usize),
    Window(u32),
    /// Another window of it.
    NewWindow(usize),
    /// Keep it in the dock, or stop keeping it.
    Pin(usize),
    Move(usize, usize),
    /// The application view.
    Apps,
    Trash,
    AskEmpty,
}

pub enum Artwork<'a> {
    App(&'a Item),
    System(&'static str),
}

enum Menu {
    App(String),
    Trash,
}

/// Draws the icon of an item to the given side, in pixels.
pub type Draw<'a> = dyn FnMut(Artwork<'_>, u32) -> Option<Vec<u8>> + 'a;

#[derive(Default)]
pub struct View {
    pub preferences: super::preferences::Preferences,
    pub width: Option<u32>,
    // A click can change the requested size before Wayland configures the next
    // buffer. Hit regions must still describe the frame being committed.
    painted: Option<Layout>,
    first: usize,
    texture_side: u32,
    wave: crate::wave::Wave,
    /// The application whose menu is open.
    menu: Option<Menu>,
    /// Horizontal fraction within the selected icon, retained while pointing into its menu.
    menu_offset: f32,
    panel: Option<crate::menu::Panel>,
    pub trash_full: bool,
    system: HashMap<&'static str, Option<TextureHandle>>,
    page: usize,
    icons: HashMap<String, Option<TextureHandle>>,
}

/// Where the line between the pinned applications and the rest goes: before this position.
fn split(items: &[Item]) -> Option<usize> {
    let at = items.iter().position(|item| !item.pinned)?;
    (at > 0).then_some(at)
}

/// One layout for painting, pointer hit tests and the compositor's input region.
/// The launcher never scrolls. Shrink the label gutters first, then icons down to
/// a 40-point target. Beyond that two arrows pan through the complete list.
#[derive(Clone, Copy)]
pub struct Layout {
    first: usize,
    last: usize,
    split: Option<usize>,
    side: f32,
    step: f32,
    height: f32,
    arrow: f32,
    count: usize,
    trash: bool,
    gap: f32,
    width: f32,
    popup: Option<Popup>,
    configured_room: Option<f32>,
}

impl Layout {
    pub fn new(items: &[Item], limit: u32, offset: usize, icon_size: u8, trash: bool) -> Self {
        let count = items.len();
        let limit = limit as f32;
        let split = split(items);
        let fixed = 1 + usize::from(trash);
        // Keep both fixed controls and at least one app reachable on small screens.
        let gap = if limit < 200. { 0. } else { BREAK };
        let gaps = gap * (usize::from(split.is_some()) + usize::from(trash)) as f32;
        let room = (limit - 2.0 * PAD - gaps).max(0.0);
        let capacity = (room / 40.0) as usize;
        let arrow = if capacity < count + fixed {
            ((room - 40.0 * (fixed + 1) as f32) / 2.0).clamp(0.0, 28.0)
        } else {
            0.0
        };
        let available = room - 2.0 * arrow;
        let visible = count.min(((available / 40.0) as usize).saturating_sub(fixed).max(1));
        let step = (available / (visible + fixed) as f32).min(f32::from(icon_size) + CELL_PADDING);
        let height = (step - CELL_PADDING).floor().max(28.0) + HEIGHT_PADDING;
        let first = offset.min(count - visible);
        let width = step * (visible + fixed) as f32 + 2.0 * (PAD + arrow) + gaps;
        let side = ((limit - width).max(0.0) * 0.5).floor().min(SIDE);
        Self {
            first,
            last: first + visible,
            split,
            side,
            step,
            height,
            arrow,
            count,
            trash,
            gap,
            width,
            popup: None,
            configured_room: None,
        }
    }

    fn room(self) -> f32 {
        self.configured_room
            .unwrap_or_else(|| self.popup.map_or(LABEL_ROOM, Popup::room))
    }

    /// The same EGL buffer fits every menu and page on this output. Only
    /// reserve the space needed by currently visible icons. The first page is
    /// the tallest. Transparent pixels above the pill never receive input.
    pub fn surface(self, items: &[Item]) -> Self {
        let width = self.size().0 as f32;
        let mut room = LABEL_ROOM;
        if self.trash {
            room = room.max(Popup::trash(self.count + 1, 0., width).room());
        }
        for item in &items[self.first..self.last] {
            room = room.max(Popup::new(item, 0, 0, 0., width).room());
        }
        self.configured(self.height + room)
    }

    /// The compositor may deliver more frame callbacks before acknowledging
    /// set_size. Anchor icons and input to the bottom of the *current* buffer.
    fn configured(mut self, height: f32) -> Self {
        let room = (height - self.height).max(0.0);
        if let Some(mut popup) = self.popup {
            let offset = room - popup.room();
            popup.rect = popup.rect.translate(vec2(0., offset));
            self.popup = (offset >= 0.).then_some(popup);
        }
        self.configured_room = Some(room);
        self
    }

    pub fn menu_input(self) -> Option<[i32; 4]> {
        self.popup.map(Popup::input)
    }

    fn cell(self, index: usize) -> Rect {
        let slot = index.min(self.last) - self.first + usize::from(index > self.count);
        let past = if self.split.is_some_and(|at| {
            index >= self.count || (self.first < at && at <= self.last && index >= at)
        }) {
            self.gap
        } else {
            0.0
        };
        let left = self.side
            + PAD
            + self.arrow
            + slot as f32 * self.step
            + past
            + if index > self.count { self.gap } else { 0.0 };
        Rect::from_min_size(pos2(left, self.room()), vec2(self.step, self.height))
    }

    pub fn pill(self) -> Rect {
        Rect::from_min_size(pos2(self.side, self.room()), vec2(self.width, self.height))
    }

    pub fn size(self) -> (u32, u32) {
        (
            (self.width + 2.0 * self.side).round() as u32,
            (self.room() + self.height) as u32,
        )
    }

    fn button(self, right: bool) -> Rect {
        let x = if right {
            self.pill().right() - PAD - self.arrow
        } else {
            self.side + PAD
        };
        Rect::from_min_size(pos2(x, self.room()), vec2(self.arrow, self.height))
    }

    fn can_pan(self, right: bool) -> bool {
        if right {
            self.last < self.count
        } else {
            self.first > 0
        }
    }

    fn arrows(self, ui: &Ui, palette: &Palette) -> Option<usize> {
        if self.arrow == 0.0 {
            return None;
        }
        let mut next = None;
        for right in [false, true] {
            let rect = self.button(right);
            let enabled = self.can_pan(right);
            let response = ui.interact(rect, ui.scope_id().with(("pan", right)), Sense::click());
            let ink = if !enabled {
                palette.border_default
            } else if response.hovered() {
                palette.accent_default
            } else {
                palette.text_secondary
            };
            let tip = rect.center();
            let dir = if right { 1.0 } else { -1.0 };
            for y in [-5.0, 5.0] {
                ui.painter().line_segment(
                    [tip + vec2(-dir * 2.5, y), tip + vec2(dir * 2.5, 0.0)],
                    Stroke::new(1.8, color(ink)),
                );
            }
            if enabled && response.clicked() {
                let page = self.last - self.first;
                next = Some(if right {
                    self.last.min(self.count - page)
                } else {
                    self.first.saturating_sub(page)
                });
            }
        }
        next
    }
}

impl View {
    pub fn refresh_icons(&mut self) {
        self.icons.clear();
        self.system.clear();
    }

    pub fn layout(&self, items: &[Item]) -> Layout {
        let mut layout = Layout::new(
            items,
            self.width.unwrap_or(800),
            self.first,
            self.preferences.icon_size,
            self.preferences.trash,
        );
        if matches!(self.menu, Some(Menu::Trash)) && layout.trash {
            let index = items.len() + 1;
            layout.popup = Some(Popup::trash(
                index,
                layout.cell(index).center().x,
                layout.size().0 as f32,
            ));
        } else if let Some(Menu::App(id)) = &self.menu
            && let Some(index) = (layout.first..layout.last).find(|&i| items[i].id == *id)
            && (items[index].entry.is_some() || !items[index].windows.is_empty())
        {
            layout.popup = Some(Popup::new(
                &items[index],
                index,
                self.page,
                layout.cell(index).center().x,
                layout.size().0 as f32,
            ));
        }
        layout
    }

    pub fn painted(&self) -> Option<Layout> {
        self.painted
    }

    pub fn menu_open(&self) -> bool {
        self.menu.is_some()
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        palette: &Palette,
        items: &[Item],
        windows: &[Window],
        draw: &mut Draw<'_>,
    ) -> Option<Click> {
        let wanted = self.layout(items);
        let layout = wanted.configured(ui.max_rect().height());
        self.painted = Some(layout);
        if wanted.popup.is_none() {
            self.panel = None;
            self.menu = None;
        }
        self.first = layout.first;
        let pill = layout.pill();
        let side = ((layout.height - HEIGHT_PADDING) * (1.0 + ZOOM) * ui.ctx().pixels_per_point())
            .ceil() as u32;
        // Reuse the larger texture when shrinking. A slider drag should not
        // rerasterize every icon at every intermediate pixel size.
        if self.texture_side < side || self.texture_side > side.saturating_mul(2) {
            self.refresh_icons();
            self.texture_side = side;
        }
        ui.painter().add(nodalix_shell::theme::floating(
            ui.ctx(),
            pill,
            palette,
            nodalix_shell::theme::Finish::Dock,
        ));
        if let Some(first) = layout.arrows(ui, palette) {
            self.first = first;
            self.menu = None;
            ui.ctx().request_repaint();
        }
        if let Some(at) = layout
            .split
            .filter(|at| layout.first < *at && *at < layout.last)
        {
            let x = layout.cell(at).left() - layout.gap / 2.0;
            ui.painter().vline(
                x,
                pill.shrink(16.0).y_range(),
                Stroke::new(1.0, color(palette.border_default)),
            );
        }

        if layout.trash {
            ui.painter().vline(
                layout.cell(items.len() + 1).left() - layout.gap * 0.5,
                pill.shrink(16.).y_range(),
                Stroke::new(1.0, color(palette.border_default)),
            );
        }
        let mut clicked = None;
        let mut hovered = None;
        let duration = if self.preferences.magnify {
            ui.ctx().global_style().animation_time
        } else {
            0.0
        };
        let (now, pointer, primary) = ui.input(|input| {
            (
                input.time,
                input.pointer.hover_pos(),
                input.pointer.primary_down(),
            )
        });
        // Keep the wave under the menu owner even when the pointer leaves
        // the pill. A secondary press must not play the launch animation.
        let owner = wanted.popup.map(|popup| popup.index);
        let focus = owner
            .map(|index| layout.cell(index).center().x + self.menu_offset * layout.step)
            .or_else(|| pointer.filter(|pos| pill.contains(*pos)).map(|pos| pos.x));
        if self.wave.follow(
            now,
            focus,
            self.preferences.magnification.strength(),
            duration,
        ) {
            ui.ctx().request_repaint();
        }
        // A press that lands on nothing that keeps the menu open puts it away.
        let mut away = ui.input(|input| {
            input.pointer.any_click()
                || (input.pointer.hover_pos().is_none()
                    && input
                        .events
                        .iter()
                        .any(|e| matches!(e, egui::Event::PointerGone)))
        });
        for index in
            (layout.first..layout.last).chain(items.len()..=items.len() + usize::from(layout.trash))
        {
            let area = layout.cell(index);
            let item = items.get(index);
            let id = item.map_or("", |item| item.id.as_str());
            let pinned = item.is_some_and(|item| item.pinned);
            let sense = if pinned {
                Sense::click_and_drag()
            } else {
                Sense::click()
            };
            let response = ui.interact(
                area,
                ui.scope_id()
                    .with(("item", item.is_none(), index > items.len(), id)),
                sense,
            );
            let lit = nodalix_shell::theme::emphasis(
                ui.ctx(),
                response.id,
                owner.map_or_else(
                    || response.hovered() || response.dragged(),
                    |at| at == index,
                ),
            );
            if pinned
                && (response.dragged_by(PointerButton::Primary)
                    || response.drag_stopped_by(PointerButton::Primary))
                && let Some(at) = response.interact_pointer_pos()
            {
                let target = (layout.first..layout.last)
                    .find(|&to| items[to].pinned && layout.cell(to).contains(at))
                    .or_else(|| {
                        let to = if layout.first > 0 && layout.button(false).contains(at) {
                            layout.first - 1
                        } else if layout.button(true).contains(at) {
                            layout.last
                        } else {
                            return None;
                        };
                        items.get(to).is_some_and(|item| item.pinned).then_some(to)
                    });
                if let Some(to) = target.filter(|&to| to != index) {
                    let slot = to.clamp(layout.first, layout.last - 1);
                    let x = if to > index {
                        layout.cell(slot).right()
                    } else {
                        layout.cell(slot).left()
                    };
                    ui.painter().vline(
                        x,
                        pill.shrink(12.0).y_range(),
                        Stroke::new(2.0, color(palette.accent_default)),
                    );
                    if response.drag_stopped_by(PointerButton::Primary) {
                        clicked = Some(Click::Move(index, to));
                        self.menu = None;
                    }
                }
            }
            if lit > 0.0 {
                ui.painter().rect_filled(
                    area.shrink2(vec2(2.0, 4.0)),
                    12.0,
                    color(palette.surface_raised).gamma_multiply(0.38 * lit),
                );
            }
            if self.preferences.labels && response.hovered() {
                hovered = Some((index, area));
            }
            // Neighbours follow a little, but the event regions never move.
            let picture = if duration > 0.0 {
                let lift = self.wave.at(area.center().x, layout.step);
                let press = nodalix_shell::theme::emphasis(
                    ui.ctx(),
                    response.id.with("press"),
                    primary && response.is_pointer_button_down_on(),
                );
                lifted(area, lift, press)
            } else {
                lifted(area, 0.0, 0.0)
            };
            let Some(item) = item else {
                let trash = index > items.len();
                let night = color(palette.surface_panel).r() < 128;
                let name = match (trash, self.trash_full) {
                    (true, false) if night => "user-trash-dark",
                    (true, true) if night => "user-trash-full-dark",
                    (false, _) => "view-app-grid",
                    (true, false) => "user-trash",
                    (true, true) => "user-trash-full",
                };
                let tex = self.system.entry(name).or_insert_with(|| {
                    let side = self.texture_side;
                    let image = if trash {
                        basket::image(side, night, self.trash_full)
                    } else {
                        let data = draw(Artwork::System(name), side)?;
                        egui::ColorImage::from_rgba_premultiplied([side as usize; 2], &data)
                    };
                    Some(ui.ctx().load_texture(name, image, TextureOptions::LINEAR))
                });
                if let Some(tex) = tex {
                    egui::Image::new(&*tex).paint_at(ui, picture);
                } else {
                    fallback(ui, palette, picture, trash, self.trash_full);
                }
                if response.clicked() {
                    clicked = Some(if trash { Click::Trash } else { Click::Apps });
                } else if trash
                    && response.secondary_clicked()
                    && !matches!(self.menu, Some(Menu::Trash))
                {
                    self.menu_offset = menu_offset(area, pointer);
                    self.menu = Some(Menu::Trash);
                    away = false;
                }
                continue;
            };
            self.icon(ui, palette, item, picture, draw);
            if self.preferences.indicators && !item.windows.is_empty() {
                let active = nodalix_shell::theme::emphasis(
                    ui.ctx(),
                    response.id.with("running"),
                    item.active,
                );
                let width = 5.0 + active * 11.0;
                let ink = if item.active {
                    palette.accent_default
                } else {
                    palette.text_tertiary
                };
                let dot = Rect::from_center_size(
                    pos2(area.center().x, pill.bottom() - 5.0),
                    vec2(width, 4.0),
                );
                ui.painter().rect_filled(dot, 2.0, color(ink));
            }
            let choose = self.preferences.primary == Primary::Choose && item.windows.len() > 1;
            if (response.secondary_clicked() && (item.entry.is_some() || !item.windows.is_empty()))
                || (response.clicked() && choose)
            {
                if !matches!(&self.menu,Some(Menu::App(id)) if *id==item.id) {
                    self.menu_offset = menu_offset(area, pointer);
                    self.menu = Some(Menu::App(item.id.clone()));
                    self.page = 0;
                    away = false;
                }
            } else if response.clicked() {
                clicked = Some(Click::Item(index));
            } else if response.clicked_by(PointerButton::Middle) {
                clicked = Some(Click::NewWindow(index));
            }
        }

        if let Some(popup) = layout.popup {
            // A click can switch applications in this very frame. Do not copy
            // the old app's page onto the new menu.
            let target = items.get(popup.index);
            let current = match (&self.menu, target) {
                (Some(Menu::App(id)), Some(item)) => *id == item.id,
                (Some(Menu::Trash), None) => true,
                _ => false,
            };
            if !current {
                ui.ctx().request_repaint();
                return clicked;
            }
            if ui.input(|input| {
                input
                    .pointer
                    .interact_pos()
                    .is_some_and(|p| popup.rect.contains(p))
                    && input.pointer.any_click()
            }) {
                away = false;
            }
            let (action, page) = popup.show(
                ui,
                palette,
                target,
                windows,
                self.trash_full,
                &mut self.panel,
            );
            self.page = page;
            if let Some(action) = action {
                clicked = Some(action);
                away = true;
            }
        } else if self.menu.is_none()
            && let Some((index, area)) = hovered
        {
            let name = if index > items.len() {
                if self.trash_full {
                    "Papelera"
                } else {
                    "Papelera vacía"
                }
            } else {
                items
                    .get(index)
                    .map_or("Aplicaciones", |item| item.name.as_str())
            };
            label(ui, palette, area, name);
        }
        if away {
            self.panel = None;
            self.menu = None;
        }
        clicked
    }

    fn icon(
        &mut self,
        ui: &Ui,
        palette: &Palette,
        item: &Item,
        picture: Rect,
        draw: &mut Draw<'_>,
    ) {
        let texture = self.icons.entry(item.id.clone()).or_insert_with(|| {
            let side = self.texture_side;
            let pixels = draw(Artwork::App(item), side)?;
            let size = [side as usize, side as usize];
            let image = egui::ColorImage::from_rgba_premultiplied(size, &pixels);
            Some(
                ui.ctx()
                    .load_texture(&item.id, image, TextureOptions::LINEAR),
            )
        });
        if let Some(texture) = texture {
            egui::Image::new(&*texture).paint_at(ui, picture);
            return;
        }
        // No icon to show: its first letter on a tile.
        ui.painter()
            .rect_filled(picture, 12.0, color(palette.accent_subtle));
        ui.painter().text(
            picture.center(),
            Align2::CENTER_CENTER,
            item.name.chars().next().unwrap_or('?'),
            FontId::proportional(picture.width() * 0.5),
            color(palette.accent_text),
        );
    }
}

/// Recovery sessions without a theme still have two distinct, legible controls.
fn fallback(ui: &Ui, palette: &Palette, area: Rect, trash: bool, full: bool) {
    let ink = color(palette.text_primary);
    let at = area.center();
    let unit = area.width() / 10.;
    if trash {
        let bin = Rect::from_center_size(at + vec2(0., unit), vec2(5.5 * unit, 6. * unit));
        ui.painter()
            .rect_stroke(bin, unit, Stroke::new(1.8, ink), egui::StrokeKind::Inside);
        ui.painter().hline(
            bin.expand(unit).x_range(),
            bin.top() - unit,
            Stroke::new(1.8, ink),
        );
        if full {
            ui.painter()
                .rect_filled(bin.shrink(unit), 0., color(palette.accent_default));
        }
    } else {
        for x in [-2., 2.] {
            for y in [-2., 2.] {
                ui.painter().rect_filled(
                    Rect::from_center_size(at + vec2(x, y) * unit, vec2(3., 3.) * unit),
                    unit,
                    ink,
                );
            }
        }
    }
}

fn menu_offset(area: Rect, pointer: Option<egui::Pos2>) -> f32 {
    pointer.map_or(0.0, |at| {
        ((at.x - area.center().x) / area.width().max(1.0)).clamp(-0.5, 0.5)
    })
}

/// A short text over the pill, anchored to the icon in this frame.
fn label(ui: &Ui, palette: &Palette, area: Rect, text: &str) -> Rect {
    let mut job = egui::text::LayoutJob::simple_singleline(
        text.to_owned(),
        FontId::proportional(13.0),
        color(palette.text_primary),
    );
    job.wrap.max_width = (ui.max_rect().width() - 20.0).clamp(1.0, 2.0 * SIDE);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(job);
    let chip = Rect::from_center_size(
        pos2(area.center().x, area.top() - LABEL_ROOM / 2.0 - 3.0),
        galley.size() + vec2(20.0, 10.0),
    );
    // Near an end it is pushed back inside the surface.
    let inside = ui.max_rect();
    let shift = (inside.left() - chip.left()).max(0.0) - (chip.right() - inside.right()).max(0.0);
    let chip = chip.translate(vec2(shift, 0.0));
    ui.painter().add(nodalix_shell::theme::material(
        ui.ctx(),
        chip,
        8,
        palette.surface_raised,
        nodalix_shell::theme::Finish::Notice,
        1.0,
    ));
    ui.painter()
        .galley(chip.min + vec2(10.0, 5.0), galley, Color32::PLACEHOLDER);
    chip
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preferences::DEFAULT_ICON;
    const CELL: f32 = DEFAULT_ICON as f32 + CELL_PADDING;
    const HEIGHT: f32 = DEFAULT_ICON as f32 + HEIGHT_PADDING;
    use egui::{Event, Modifiers, Pos2, RawInput};
    use nodalia_theme::{Accent, Mode};

    fn cell(items: &[Item], index: usize) -> Rect {
        Layout::new(items, 800, 0, DEFAULT_ICON, true).cell(index)
    }
    fn pill(items: &[Item]) -> Rect {
        Layout::new(items, 800, 0, DEFAULT_ICON, true).pill()
    }
    fn size(items: &[Item]) -> (u32, u32) {
        Layout::new(items, 800, 0, DEFAULT_ICON, true).size()
    }

    fn item(id: &str, pinned: bool) -> Item {
        Item {
            entry: Some(0),
            id: id.into(),
            name: id.into(),
            pinned,
            windows: Vec::new(),
            active: false,
        }
    }

    #[test]
    fn magnified_icons_clear_labels_neighbours_and_running_marks() {
        for step in [27.0, 40.0, 48.0, CELL] {
            let area = Rect::from_min_size(pos2(0.0, LABEL_ROOM), vec2(step, HEIGHT));
            for phase in 0..=100 {
                for press in [0.0, 0.5, 1.0] {
                    let picture = lifted(area, phase as f32 / 100.0, press);
                    assert!(picture.left() >= area.left() && picture.right() <= area.right());
                    assert!(picture.top() > LABEL_ROOM - 7.0);
                    assert!(picture.bottom() <= area.bottom() - 8.0);
                }
            }
        }
    }

    #[test]
    fn sizes_keep_the_launcher_clickable_and_the_zoom_clear_of_labels() {
        let mut screen = Screen::new();
        for size in [28, 44, 64, 32] {
            screen.view.preferences.icon_size = size;
            screen.frame(vec![]);
            let layout = screen.view.layout(&screen.items);
            let area = layout.cell(0);
            let icon = lifted(area, 0.0, 0.0);
            assert_eq!(icon.width(), f32::from(size));
            assert_eq!(layout.pill().height(), f32::from(size) + HEIGHT_PADDING);
            assert!(screen.view.texture_side >= (icon.width() * (1.0 + ZOOM)).ceil() as u32);
            for phase in 0..=100 {
                let zoomed = lifted(area, phase as f32 / 100.0, 0.0);
                assert!(zoomed.top() >= LABEL_ROOM - 6.01);
                assert!(zoomed.bottom() <= area.bottom() - 8.0);
                assert!(zoomed.right() <= layout.cell(1).left());
            }
            let launcher = layout.cell(screen.items.len()).center();
            assert_eq!(
                screen.click(launcher, PointerButton::Primary),
                Some(Click::Apps)
            );
            assert_eq!(
                screen.click(area.center(), PointerButton::Primary),
                Some(Click::Item(0))
            );
        }
    }

    #[test]
    fn large_icons_fit_each_display_independently() {
        let items: Vec<_> = (0..5).map(|i| item(&i.to_string(), true)).collect();
        let wide = Layout::new(&items, 1920, 0, 64, false);
        let narrow = Layout::new(&items, 260, 0, 64, false);
        assert!(narrow.size().0 <= 260);
        assert!(narrow.step >= 40.0);
        assert_eq!(narrow.last, items.len());
        assert!(narrow.height < wide.height);
        assert_eq!(lifted(wide.cell(0), 0.0, 0.0).width(), 64.0);
        assert!((lifted(narrow.cell(0), 0.0, 0.0).width() - 29.0).abs() < 0.001);
    }

    #[test]
    fn switching_icon_theme_drops_cached_misses_and_keeps_context() {
        let mut screen = Screen::new();
        assert_eq!(screen.view.icons.len(), 2);
        screen.view.menu = Some(Menu::App("a".into()));
        screen.view.refresh_icons();
        assert!(screen.view.icons.is_empty());
        assert!(screen.view.menu_open());
        screen.frame(vec![]);
        assert_eq!(screen.view.icons.len(), 2);
    }

    struct Screen {
        ctx: egui::Context,
        view: View,
        items: Vec<Item>,
        windows: Vec<Window>,
        reserved: bool,
        first_icon: Option<Rect>,
    }

    impl Screen {
        fn new() -> Self {
            let mut screen = Self {
                ctx: egui::Context::default(),
                view: View::default(),
                windows: Vec::new(),
                reserved: false,
                first_icon: None,
                items: vec![item("a", true), item("b", false)],
            };
            screen.frame(Vec::new());
            screen
        }

        fn frame(&mut self, events: Vec<Event>) -> Option<Click> {
            let palette = Mode::Light.palette_with(Accent::Nodalix);
            let (width, height) = self.layout().size();
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    vec2(width as f32, height as f32),
                )),
                events,
                ..RawInput::default()
            };
            let mut clicked = None;
            let mut frame = self.ctx.run_ui(input, |ui| {
                clicked = self
                    .view
                    .show(ui, &palette, &self.items, &self.windows, &mut |_, _| None);
            });
            // The mock has no icon files. Inspect the actual fallback tile,
            // including the lift and press transforms applied by the painter.
            self.first_icon = frame.shapes.iter().find_map(|drawn| match &drawn.shape {
                egui::Shape::Rect(tile) if tile.fill == color(palette.accent_subtle) => {
                    Some(tile.rect)
                }
                _ => None,
            });
            frame.textures_delta.clear();
            clicked
        }

        fn click(&mut self, at: Pos2, button: PointerButton) -> Option<Click> {
            let button = |pressed| Event::PointerButton {
                pos: at,
                button,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(at)]);
            self.frame(vec![button(true)]);
            let clicked = self.frame(vec![button(false)]);
            self.frame(Vec::new());
            clicked
        }
    }

    impl Screen {
        fn running(&mut self, count: u32) {
            self.windows = (1..=count)
                .map(|id| Window {
                    id,
                    app_id: "a".into(),
                    title: format!("Proyecto {id} {}", "áéí".repeat(80)),
                    active: id == 1,
                    ..Window::default()
                })
                .collect();
            self.items[0].windows = self.windows.iter().map(|w| w.id).collect();
            self.frame(vec![]);
        }

        fn layout(&self) -> Layout {
            let content = self.view.layout(&self.items);
            if self.reserved {
                content.surface(&self.items)
            } else {
                content
            }
        }
    }

    #[test]
    fn choose_opens_only_for_multiple_windows_and_reports_the_exact_handle() {
        let mut screen = Screen::new();
        screen.view.preferences.primary = Primary::Choose;
        screen.view.preferences.labels = false;
        screen.running(1);
        let icon = screen.layout().cell(0).center();
        assert_eq!(
            screen.click(icon, PointerButton::Primary),
            Some(Click::Item(0))
        );
        assert!(!screen.view.menu_open());
        screen.running(3);
        assert_eq!(screen.click(icon, PointerButton::Primary), None);
        let menu = screen.layout().popup.unwrap();
        assert_eq!(
            screen.click(menu.row(1).center(), PointerButton::Primary),
            Some(Click::Window(2))
        );
        assert!(!screen.view.menu_open());
        assert_eq!(screen.layout().menu_input(), None);
        assert_eq!(screen.layout().cell(0).center(), icon);
    }

    #[test]
    fn a_secondary_click_always_lists_windows_and_only_known_apps_can_be_pinned() {
        let mut screen = Screen::new();
        screen.running(2);
        screen.items[0].entry = None;
        screen.items[0].pinned = false;
        screen.frame(vec![]);
        let icon = screen.layout().cell(0).center();
        assert_eq!(screen.click(icon, PointerButton::Secondary), None);
        let popup = screen.layout().popup.unwrap();
        assert!(!popup.rect.contains(popup.row(2).center()));
        assert_eq!(
            screen.click(popup.row(0).center(), PointerButton::Primary),
            Some(Click::Window(1))
        );
    }

    #[test]
    fn the_menu_stays_inside_each_output_and_tracks_the_bottom_anchor() {
        for width in [160, 240, 320, 800, 1920] {
            for size in [28, 44, 64] {
                let mut screen = Screen::new();
                screen.view.width = Some(width);
                screen.view.preferences.icon_size = size;
                screen.running(12);
                let closed = screen.layout();
                let icon = closed.cell(0).center();
                screen.click(icon, PointerButton::Secondary);
                let open = screen.layout();
                let [left, top, w, h] = open.menu_input().unwrap();
                assert!(left >= 0 && left + w <= open.size().0 as i32);
                assert!(left as f32 <= icon.x && icon.x < (left + w) as f32);
                assert_eq!((top + h) as f32, open.pill().top());
                assert_eq!(closed.size().0, open.size().0);
                assert_eq!(
                    closed.size().1 as f32 - icon.y,
                    open.size().1 as f32 - open.cell(0).center().y
                );
                screen.frame(vec![Event::PointerGone]);
                assert!(!screen.view.menu_open());
            }
        }
    }

    #[test]
    fn changing_pages_and_closing_windows_cannot_activate_a_stale_row() {
        let mut screen = Screen::new();
        screen.running(11);
        screen.click(screen.layout().cell(0).center(), PointerButton::Secondary);
        for page in [1, 2] {
            let menu = screen.layout().popup.unwrap();
            let next = menu.row(5).right_center() - vec2(18.0, 0.0);
            assert_eq!(screen.click(next, PointerButton::Primary), None);
            assert_eq!(screen.layout().popup.unwrap().page, page);
        }
        let menu = screen.layout().popup.unwrap();
        assert_eq!(
            screen.click(menu.row(0).center(), PointerButton::Primary),
            Some(Click::Window(11))
        );
        screen.click(screen.layout().cell(0).center(), PointerButton::Secondary);
        let menu = screen.layout().popup.unwrap();
        assert_eq!(menu.page, 0);
        let next = menu.row(5).right_center() - vec2(18.0, 0.0);
        screen.click(next, PointerButton::Primary);
        screen.running(2);
        let menu = screen.layout().popup.unwrap();
        assert_eq!(menu.page, 0);
        assert_eq!(
            screen.click(menu.row(1).center(), PointerButton::Primary),
            Some(Click::Window(2))
        );
        screen.click(screen.layout().cell(0).center(), PointerButton::Secondary);
        screen.items.remove(0);
        assert_eq!(screen.frame(vec![]), None);
        assert!(!screen.view.menu_open());
    }

    #[test]
    fn retained_menu_tracks_only_visible_titles_and_sleeps_when_unchanged() {
        let mut screen = Screen::new();
        screen.running(7);
        screen.click(screen.layout().cell(0).center(), PointerButton::Secondary);
        screen.frame(vec![]);
        let host = screen.view.panel.as_ref().unwrap().host();
        let tree = host.core().dump();
        assert!(tree.contains("Proyecto 1") && tree.contains("Proyecto 5"));
        assert!(!tree.contains("Proyecto 6"));
        let nodes = host.core().len();
        screen.windows[0].title = "Código · render.rs".into();
        screen.windows[0].active = false;
        screen.windows[1].active = true;
        screen.frame(vec![]);
        let host = screen.view.panel.as_ref().unwrap().host();
        assert_eq!(host.core().len(), nodes);
        assert!(host.core().dump().contains("Código · render.rs"));
        assert_eq!(host.work().built, 0);
        screen.frame(vec![]);
        let work = screen.view.panel.as_ref().unwrap().host().work();
        assert_eq!((work.built, work.laid_out, work.painted), (0, 0, 0));
        screen.frame(vec![Event::PointerGone]);
        assert!(screen.view.panel.is_none());
    }

    #[test]
    fn the_active_dot_is_visible_and_centred_on_its_window() {
        let mut screen = Screen::new();
        screen.running(3);
        screen.click(screen.layout().cell(0).center(), PointerButton::Secondary);
        for active in [0, 2, 1] {
            for (i, win) in screen.windows.iter_mut().enumerate() {
                win.active = i == active;
            }
            screen.frame(vec![]);
            let mut marks = Vec::new();
            let host = screen.view.panel.as_ref().unwrap().host();
            host.core().replay_all(|node| {
                for command in node.commands {
                    if let nodui_core::scene::Command::Rect {
                        rect, radius, fill, ..
                    } = command
                        && *radius == 3.0
                        && fill.a > 0
                    {
                        assert_eq!((rect.width(), rect.height()), (6., 6.));
                        marks.push(node.origin.y + rect.min.y + 3.);
                    }
                }
            });
            assert_eq!(marks, vec![active as f32 * 32. + 16.]);
        }
    }

    #[test]
    fn a_partial_snapshot_disarms_the_held_menu_row() {
        let mut screen = Screen::new();
        screen.running(2);
        screen.click(screen.layout().cell(0).center(), PointerButton::Secondary);
        let pos = screen.layout().popup.unwrap().row(0).center();
        let press = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        screen.frame(vec![Event::PointerMoved(pos)]);
        screen.frame(vec![press(true)]);
        let window = screen.windows.remove(0);
        screen.frame(vec![]);
        assert!(screen.view.panel.is_none());
        screen.windows.insert(0, window);
        assert_eq!(screen.frame(vec![press(false)]), None);
    }

    #[test]
    fn closing_a_window_between_press_and_release_never_picks_its_replacement() {
        let mut screen = Screen::new();
        screen.running(3);
        screen.click(screen.layout().cell(0).center(), PointerButton::Secondary);
        let pos = screen.layout().popup.unwrap().row(0).center();
        let press = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        screen.frame(vec![Event::PointerMoved(pos)]);
        screen.frame(vec![press(true)]);
        screen.items[0].windows.remove(0);
        screen.windows.remove(0);
        screen.frame(vec![]);
        assert_eq!(screen.frame(vec![press(false)]), None);
    }

    #[test]
    fn opening_switching_paging_and_dismissing_never_resize_the_dock_surface() {
        for width in [320, 800, 1920] {
            for count in [0, 1, 4, 6, 12] {
                let mut screen = Screen::new();
                screen.reserved = true;
                screen.view.width = Some(width);
                screen.running(count);
                let closed = screen.layout();
                let check = |screen: &Screen| {
                    let painted = screen.view.painted().unwrap();
                    assert_eq!(painted.size(), closed.size());
                    assert_eq!(painted.pill(), closed.pill());
                    assert_eq!(painted.cell(0), closed.cell(0));
                    let [_, y, _, h] = painted.menu_input().unwrap();
                    assert!(y >= 0);
                    assert_eq!((y + h) as f32, closed.pill().top());
                };
                screen.click(closed.cell(0).center(), PointerButton::Secondary);
                check(&screen);
                if count > 5 {
                    let more = screen.layout().popup.unwrap().row(5).right_center() - vec2(18., 0.);
                    screen.click(more, PointerButton::Primary);
                    assert_eq!(screen.layout().popup.unwrap().page, 1);
                    check(&screen);
                }
                for target in [1, screen.items.len() + 1] {
                    screen.click(closed.cell(target).center(), PointerButton::Secondary);
                    assert_eq!(screen.layout().popup.unwrap().index, target);
                    check(&screen);
                }
                screen.frame(vec![Event::PointerGone]);
                screen.frame(vec![]);
                assert_eq!(screen.layout().size(), closed.size());
                assert!(screen.view.painted().unwrap().menu_input().is_none());
            }
        }
    }

    #[test]
    fn right_click_and_entering_the_menu_keep_the_hovered_icon_still() {
        let mut screen = Screen::new();
        screen.reserved = true;
        screen.running(3);
        let pos = screen.layout().cell(0).center() + vec2(12., 0.);
        screen.frame(vec![Event::PointerMoved(pos)]);
        for _ in 0..40 {
            screen.frame(vec![]);
        }
        let icon = screen.first_icon.expect("hovered icon");
        assert!(icon.width() > f32::from(DEFAULT_ICON));
        for pressed in [true, false] {
            screen.frame(vec![Event::PointerButton {
                pos,
                button: PointerButton::Secondary,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
            for _ in 0..20 {
                screen.frame(vec![]);
                assert_eq!(screen.first_icon, Some(icon));
            }
        }
        let row = screen.layout().popup.unwrap().row(0).center();
        screen.frame(vec![Event::PointerMoved(row)]);
        for _ in 0..40 {
            screen.frame(vec![]);
            assert_eq!(screen.first_icon, Some(icon));
        }
    }

    #[test]
    fn right_click_keeps_icons_at_the_bottom_until_configure_arrives() {
        let mut screen = Screen::new();
        screen.running(5);
        let closed = screen.layout();
        screen.click(closed.cell(0).center(), PointerButton::Secondary);
        let open = screen.layout();
        assert!(open.popup.is_some());
        let waiting = open.configured(closed.size().1 as f32);
        assert_eq!(waiting.pill(), closed.pill());
        assert_eq!(waiting.menu_input(), None);
        let shrinking = closed.configured(open.size().1 as f32);
        assert_eq!(shrinking.pill(), open.pill());
        assert_eq!(shrinking.menu_input(), None);
    }

    #[test]
    fn input_regions_follow_the_painted_frame_during_resize() {
        let mut screen = Screen::new();
        screen.running(5);
        let before = screen.layout();
        let pos = before.cell(0).center();
        let click = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        screen.frame(vec![Event::PointerMoved(pos)]);
        screen.frame(vec![click(true)]);
        screen.frame(vec![click(false)]);
        assert!(screen.layout().size().1 > before.size().1);
        let painted = screen.view.painted().unwrap();
        assert_eq!(painted.pill(), before.pill());
        assert_eq!(painted.menu_input(), None);
        screen.frame(vec![]);
        assert_eq!(
            screen.view.painted().unwrap().menu_input(),
            screen.layout().menu_input()
        );
        screen.frame(vec![Event::PointerGone]);
        assert_eq!(screen.layout().size(), before.size());
        assert!(screen.view.painted().unwrap().menu_input().is_some());
        screen.frame(vec![]);
        assert_eq!(screen.view.painted().unwrap().menu_input(), None);
    }

    #[test]
    fn the_separator_never_shifts_the_launcher_between_pages() {
        let items: Vec<_> = (0..20).map(|i| item(&i.to_string(), i < 10)).collect();
        for width in [160, 320, 480] {
            let first = Layout::new(&items, width, 0, DEFAULT_ICON, true);
            for offset in 1..items.len() {
                let page = Layout::new(&items, width, offset, DEFAULT_ICON, true);
                assert_eq!(first.cell(items.len()), page.cell(items.len()));
                assert_eq!(first.cell(items.len() + 1), page.cell(items.len() + 1));
                assert!(page.cell(items.len() + 1).right() <= page.button(true).left() + 0.001);
            }
        }
    }

    #[test]
    fn a_click_picks_the_application_under_it_or_the_view() {
        let mut screen = Screen::new();
        let [first, second, apps] = [0, 1, 2].map(|i| cell(&screen.items, i).center());
        assert_eq!(
            screen.click(first, PointerButton::Primary),
            Some(Click::Item(0))
        );
        assert_eq!(
            screen.click(second, PointerButton::Primary),
            Some(Click::Item(1))
        );
        assert_eq!(
            screen.click(apps, PointerButton::Primary),
            Some(Click::Apps)
        );
        assert_eq!(
            screen.click(first, PointerButton::Middle),
            Some(Click::NewWindow(0))
        );
    }

    #[test]
    fn the_second_button_offers_to_pin_and_a_press_on_the_offer_does_it() {
        let mut screen = Screen::new();
        let icon = cell(&screen.items, 1).center();
        assert_eq!(screen.click(icon, PointerButton::Secondary), None);
        assert!(screen.view.menu_open());
        let offer = pos2(icon.x, LABEL_ROOM / 2.0);
        assert_eq!(
            screen.click(offer, PointerButton::Primary),
            Some(Click::Pin(1))
        );
        assert!(!screen.view.menu_open());

        // A press anywhere else puts the offer away.
        screen.click(icon, PointerButton::Secondary);
        screen.click(cell(&screen.items, 0).center(), PointerButton::Primary);
        assert!(!screen.view.menu_open());
    }

    #[test]
    fn every_icon_is_reachable_even_on_a_narrow_monitor() {
        for width in [160, 240, 320, 375, 640, 800, 1366, 1920, 3840] {
            for count in [0, 1, 2, 3, 7, 16, 31, 128, 512] {
                let items: Vec<_> = (0..count)
                    .map(|i| item(&i.to_string(), i < count / 2))
                    .collect();
                let mut next = 0;
                loop {
                    let frame = Layout::new(&items, width, next, DEFAULT_ICON, true);
                    assert!(frame.size().0 <= width);
                    assert!(frame.step >= 40.0);
                    assert!(frame.cell(count).right() <= frame.pill().right() + 0.001);
                    assert!(frame.first <= next);
                    for i in frame.first..frame.last {
                        let rect = frame.cell(i);
                        assert!(frame.pill().contains(rect.center()));
                        assert!(rect.right() <= frame.cell(i + 1).left() + 0.001);
                    }
                    if !frame.can_pan(true) {
                        assert_eq!(frame.last, count);
                        break;
                    }
                    assert!(frame.last > next);
                    next = frame.last;
                }
            }
        }
    }

    #[test]
    fn changing_page_keeps_launcher_static_and_corrects_after_windows_close() {
        let mut screen = Screen::new();
        screen.items = (0..30).map(|i| item(&i.to_string(), true)).collect();
        screen.view.width = Some(320);
        screen.frame(vec![]);
        let start = screen.view.layout(&screen.items);
        let at = start.button(true).center();
        assert_eq!(screen.click(at, PointerButton::Primary), None);
        let page = screen.view.layout(&screen.items);
        assert_eq!(page.first, start.last);
        assert_eq!(start.cell(30), page.cell(30));
        assert_eq!(
            screen.click(page.cell(page.first).center(), PointerButton::Primary),
            Some(Click::Item(page.first))
        );
        screen.items.truncate(1);
        screen.frame(vec![]);
        assert_eq!(screen.view.first, 0);
    }

    #[test]
    fn dragging_a_pin_does_not_launch_it() {
        let mut screen = Screen::new();
        screen.items[1].pinned = true;
        screen.frame(vec![]);
        let from = cell(&screen.items, 0).center();
        let to = cell(&screen.items, 1).center();
        let press = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        screen.frame(vec![Event::PointerMoved(from)]);
        assert_eq!(screen.frame(vec![press(from, true)]), None);
        assert_eq!(screen.frame(vec![Event::PointerMoved(to)]), None);
        assert_eq!(
            screen.frame(vec![press(to, false)]),
            Some(Click::Move(0, 1))
        );
    }

    #[test]
    fn a_line_parts_the_pinned_from_the_rest() {
        let both = [item("a", true), item("b", false)];
        let only = [item("a", true), item("b", true)];
        assert_eq!(cell(&both, 1).left(), cell(&only, 1).left() + BREAK);
        assert_eq!(cell(&both, 2).left(), cell(&only, 2).left() + BREAK);
        assert_eq!(pill(&[]).width(), 2.0 * CELL + BREAK + 2.0 * PAD);
        let (width, height) = size(&both);
        assert!(width as f32 >= pill(&both).width() + 2.0 * SIDE);
        assert_eq!(height, 100);
    }

    #[test]
    fn fresh_install_gallery_presses_the_grid_before_the_bin() {
        let pins = crate::model::defaults()
            .iter()
            .map(|id| item(id, true))
            .collect::<Vec<_>>();
        let layout = Layout::new(&pins, 1440, 0, DEFAULT_ICON, true);
        let x = layout.pill().center().x + 50.;
        assert!(layout.cell(pins.len()).x_range().contains(x));
        assert!(!layout.cell(pins.len() + 1).x_range().contains(x));
    }

    #[test]
    fn trash_is_fixed_and_emptying_requires_a_separate_request() {
        let mut screen = Screen::new();
        let bin = screen.layout().cell(screen.items.len() + 1).center();
        assert_eq!(
            screen.click(bin, PointerButton::Primary),
            Some(Click::Trash)
        );
        assert_eq!(screen.click(bin, PointerButton::Secondary), None);
        let empty = screen.layout().popup.unwrap().row(1).center();
        assert_eq!(screen.click(empty, PointerButton::Primary), None);
        screen.view.trash_full = true;
        screen.frame(vec![]);
        assert!(screen.view.system["user-trash-full"].is_some());
        assert_eq!(
            screen.click(empty, PointerButton::Primary),
            Some(Click::AskEmpty)
        );
        assert!(!screen.view.menu_open());
        screen.click(bin, PointerButton::Secondary);
        screen.view.preferences.trash = false;
        screen.frame(vec![]);
        assert!(!screen.view.menu_open());
        assert_eq!(
            Layout::new(&[], 800, 0, DEFAULT_ICON, false).pill().width(),
            CELL + 2. * PAD
        );
    }
}
