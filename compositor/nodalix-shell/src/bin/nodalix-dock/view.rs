// SPDX-License-Identifier: GPL-3.0-or-later
//! What the dock looks like: a pill of icons with a dot under the open ones, and above it
//! the name of the one under the pointer.

use std::collections::HashMap;

use egui::{
    Align2, Color32, FontId, PointerButton, Rect, Sense, Stroke, StrokeKind, TextureHandle,
    TextureOptions, Ui, pos2, vec2,
};
use nodalia_theme::{Palette, for_egui::color};

use crate::model::Item;

/// The height of the pill.
pub const HEIGHT: f32 = 60.0;
/// Room over the pill for the name of an application.
const LABEL_ROOM: f32 = 40.0;
/// Room beside the pill for a name longer than the icon it belongs to.
const SIDE: f32 = 80.0;
const CELL: f32 = 56.0;
const ICON: f32 = 44.0;
const PAD: f32 = 6.0;
/// The room the line between pinned and other applications takes.
const BREAK: f32 = 13.0;
/// How long an icon takes to slide to another place, in seconds.
const SLIDE: f32 = 0.12;

/// What the person asked for, on the item at a position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    Item(usize),
    /// Another window of it.
    NewWindow(usize),
    /// Keep it in the dock, or stop keeping it.
    Pin(usize),
    /// The application view.
    Apps,
    /// Keep the item at `index` among the pinned, before the one at `before` or last.
    Move {
        index: usize,
        before: Option<usize>,
    },
}

/// Draws the icon of an item to the given side, in pixels.
pub type Draw<'a> = dyn FnMut(&Item, u32) -> Option<Vec<u8>> + 'a;

#[derive(Default)]
pub struct View {
    /// The application whose menu is open.
    menu: Option<String>,
    /// The application being carried along the dock.
    carried: Option<String>,
    /// Until when the icons are still sliding to their places after one was dropped.
    settling: f64,
    icons: HashMap<String, Option<TextureHandle>>,
}

/// Where the line between the pinned applications and the rest goes: before this position.
fn split(items: &[Item]) -> Option<usize> {
    let at = items.iter().position(|item| !item.pinned)?;
    (at > 0).then_some(at)
}

/// The place of the icon at `index`; the one after the last is the application view's button.
pub fn cell(items: &[Item], index: usize) -> Rect {
    let past = match split(items) {
        Some(at) if index >= at => BREAK,
        _ => 0.0,
    };
    let left = SIDE + PAD + index as f32 * CELL + past;
    Rect::from_min_size(pos2(left, LABEL_ROOM), vec2(CELL, HEIGHT))
}

/// Where an icon carried to `x` would be kept: before which item, and how many pinned ones
/// are then to its left. Nothing if it has not been brought among the pinned.
fn landing(items: &[Item], carried: usize, x: f32) -> Option<(Option<usize>, usize)> {
    let pinned: Vec<usize> = (0..items.len())
        .filter(|&index| items[index].pinned && index != carried)
        .collect();
    let place = ((x - SIDE - PAD) / CELL).floor().max(0.0) as usize;
    // An open one has to be brought past the line to be kept.
    if !items[carried].pinned && place > pinned.len() {
        return None;
    }
    let place = place.min(pinned.len());
    Some((pinned.get(place).copied(), place))
}

/// The order the icons are shown in while one is carried to `x`.
fn order(items: &[Item], carried: usize, x: f32) -> Vec<usize> {
    let mut order: Vec<usize> = (0..items.len()).collect();
    if let Some((_, place)) = landing(items, carried, x) {
        order.remove(carried);
        order.insert(place.min(order.len()), carried);
    }
    order
}

pub fn pill(items: &[Item]) -> Rect {
    let right = cell(items, items.len()).right() + PAD;
    Rect::from_min_max(pos2(SIDE, LABEL_ROOM), pos2(right, LABEL_ROOM + HEIGHT))
}

/// How big the dock's surface has to be for these items.
pub fn size(items: &[Item]) -> (u32, u32) {
    (
        (pill(items).right() + SIDE).ceil() as u32,
        (LABEL_ROOM + HEIGHT) as u32,
    )
}

impl View {
    pub fn menu_open(&self) -> bool {
        self.menu.is_some()
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        palette: &Palette,
        items: &[Item],
        draw: &mut Draw<'_>,
    ) -> Option<Click> {
        let pill = pill(items);
        ui.painter().rect(
            pill,
            18.0,
            color(palette.surface_panel).gamma_multiply(0.80),
            Stroke::new(1.0, color(palette.border_subtle)),
            StrokeKind::Inside,
        );
        if let Some(at) = split(items) {
            let x = cell(items, at).left() - BREAK / 2.0;
            ui.painter().vline(
                x,
                pill.shrink(14.0).y_range(),
                Stroke::new(1.0, color(palette.border_default)),
            );
        }

        let mut clicked = None;
        let mut hovered = None;
        // A press that lands on nothing that keeps the menu open puts it away.
        let mut away = ui.input(|input| input.pointer.any_click());
        let pointer = ui.input(|input| input.pointer.latest_pos());
        let carried = self
            .carried
            .as_ref()
            .and_then(|id| items.iter().position(|item| item.id == *id))
            .zip(pointer);
        // While one is carried the others make room where it would go.
        let mut shown: Vec<usize> = match carried {
            Some((index, at)) => order(items, index, at.x),
            None => (0..items.len()).collect(),
        };
        shown.push(items.len());
        // The carried one is drawn last, over the rest.
        let mut places: Vec<(usize, usize)> = shown.into_iter().enumerate().collect();
        places.sort_by_key(|&(_, index)| carried.is_some_and(|(carried, _)| carried == index));
        for (place, index) in places {
            let item = items.get(index);
            let id = item.map_or("", |item| item.id.as_str());
            let key = ui.scope_id().with(("item", id));
            let mut area = cell(items, place);
            let held = carried.filter(|&(carried, _)| carried == index);
            let left = match held {
                // Among the icons, short of the application view's button.
                Some((_, at)) => {
                    (at.x - CELL / 2.0).clamp(pill.left(), cell(items, items.len() - 1).left())
                }
                None => area.left(),
            };
            // They slide to their places; with nothing carried they are simply there.
            let slides = carried.is_some() || ui.input(|input| input.time) < self.settling;
            let time = if slides && held.is_none() { SLIDE } else { 0.0 };
            let left = ui.ctx().animate_value_with_time(key, left, time);
            area = area.translate(vec2(left - area.left(), 0.0));
            let response = ui.interact(area, key, Sense::click_and_drag());
            let lit = ui
                .ctx()
                .animate_bool_with_time(response.id, response.hovered(), 0.12);
            if lit > 0.0 {
                ui.painter().rect_filled(
                    area.shrink2(vec2(2.0, 4.0)),
                    12.0,
                    color(palette.control_bg_hover).gamma_multiply(lit),
                );
            }
            if response.hovered() {
                hovered = Some((index, area));
            }
            let picture = Rect::from_center_size(
                pos2(area.center().x, area.top() + 6.0 + ICON / 2.0),
                vec2(ICON, ICON),
            );
            let Some(item) = item else {
                grid_mark(ui, palette, picture);
                if response.clicked() {
                    clicked = Some(Click::Apps);
                }
                continue;
            };
            self.icon(ui, palette, item, picture, draw);
            if response.drag_started_by(PointerButton::Primary) && item.entry.is_some() {
                self.carried = Some(item.id.clone());
                self.menu = None;
            }
            if response.drag_stopped() && self.carried.as_ref() == Some(&item.id) {
                self.carried = None;
                self.settling = ui.input(|input| input.time) + f64::from(SLIDE);
                if let Some(at) = response.interact_pointer_pos().or(pointer) {
                    clicked = dropped(items, index, at.x).or(clicked);
                }
            }
            if !item.windows.is_empty() {
                let (ink, width) = if item.active {
                    (palette.accent_default, 14.0)
                } else {
                    (palette.text_tertiary, 5.0)
                };
                let dot = Rect::from_center_size(
                    pos2(area.center().x, pill.bottom() - 5.0),
                    vec2(width, 4.0),
                );
                ui.painter().rect_filled(dot, 2.0, color(ink));
            }
            if response.clicked() {
                clicked = Some(Click::Item(index));
            }
            if response.clicked_by(PointerButton::Middle) {
                clicked = Some(Click::NewWindow(index));
            }
            if response.secondary_clicked() && item.entry.is_some() {
                self.menu = Some(item.id.clone());
                away = false;
            }
        }

        // Its program may have closed while it was carried.
        if carried.is_none() && !ui.input(|input| input.pointer.any_down()) {
            self.carried = None;
        }

        let menu = self
            .menu
            .as_ref()
            .and_then(|id| items.iter().position(|item| item.id == *id));
        if let Some(index) = menu {
            let text = if items[index].pinned {
                "Quitar del dock"
            } else {
                "Fijar en el dock"
            };
            let chip = label(ui, palette, cell(items, index).center().x, text);
            let response = ui.interact(chip, ui.scope_id().with("pin"), Sense::click());
            if response.clicked() {
                clicked = Some(Click::Pin(index));
                away = true;
            }
        } else if let Some((index, area)) = hovered.filter(|_| carried.is_none()) {
            let name = items
                .get(index)
                .map_or("Aplicaciones", |item| item.name.as_str());
            label(ui, palette, area.center().x, name);
        }
        if away {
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
            let side = (ICON * ui.ctx().pixels_per_point()).round() as u32;
            let pixels = draw(item, side)?;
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
            FontId::proportional(22.0),
            color(palette.accent_text),
        );
    }
}

/// What letting go of the item at `index` at `x` changes.
fn dropped(items: &[Item], index: usize, x: f32) -> Option<Click> {
    let (before, place) = landing(items, index, x)?;
    // Back where it was.
    let now = items[..index].iter().filter(|item| item.pinned).count();
    (!items[index].pinned || place != now).then_some(Click::Move { index, before })
}

/// The application view's button: nine dots.
fn grid_mark(ui: &Ui, palette: &Palette, area: Rect) {
    for row in [-1.0, 0.0, 1.0] {
        for column in [-1.0, 0.0, 1.0] {
            ui.painter().circle_filled(
                area.center() + vec2(column, row) * 10.0,
                3.0,
                color(palette.text_primary),
            );
        }
    }
}

/// A short text over the pill, centred on `middle`. Returns where it was drawn.
fn label(ui: &Ui, palette: &Palette, middle: f32, text: &str) -> Rect {
    let mut job = egui::text::LayoutJob::simple_singleline(
        text.to_owned(),
        FontId::proportional(13.0),
        color(palette.text_primary),
    );
    job.wrap.max_width = 2.0 * SIDE;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(job);
    let chip = Rect::from_center_size(
        pos2(middle, LABEL_ROOM / 2.0),
        galley.size() + vec2(20.0, 10.0),
    );
    // Near an end it is pushed back inside the surface.
    let inside = ui.max_rect();
    let shift = (inside.left() - chip.left()).max(0.0) - (chip.right() - inside.right()).max(0.0);
    let chip = chip.translate(vec2(shift, 0.0));
    ui.painter().rect(
        chip,
        8.0,
        color(palette.surface_raised),
        Stroke::new(1.0, color(palette.border_subtle)),
        StrokeKind::Inside,
    );
    ui.painter()
        .galley(chip.min + vec2(10.0, 5.0), galley, Color32::PLACEHOLDER);
    chip
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, Pos2, RawInput};
    use nodalia_theme::{Accent, Mode};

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

    struct Screen {
        ctx: egui::Context,
        view: View,
        items: Vec<Item>,
    }

    impl Screen {
        fn new() -> Self {
            let mut screen = Self {
                ctx: egui::Context::default(),
                view: View::default(),
                items: vec![item("a", true), item("b", false)],
            };
            screen.frame(Vec::new());
            screen
        }

        fn frame(&mut self, events: Vec<Event>) -> Option<Click> {
            let palette = Mode::Light.palette_with(Accent::Nodalix);
            let (width, height) = size(&self.items);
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
                clicked = self.view.show(ui, &palette, &self.items, &mut |_, _| None);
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

    impl Screen {
        /// Press on `from`, carry to `to` and let go.
        fn drag(&mut self, from: Pos2, to: Pos2) -> Option<Click> {
            let button = |at, pressed| Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(from)]);
            self.frame(vec![button(from, true)]);
            self.frame(vec![Event::PointerMoved(to)]);
            self.frame(vec![Event::PointerMoved(to)]);
            self.frame(vec![button(to, false)])
        }
    }

    #[test]
    fn carrying_an_icon_says_where_it_goes() {
        let mut screen = Screen::new();
        screen.items = vec![item("a", true), item("b", true), item("c", false)];
        screen.frame(Vec::new());
        let [a, b, c] = [0, 1, 2].map(|i| cell(&screen.items, i).center());
        let past = |at: Pos2| pos2(at.x + CELL * 0.4, at.y);
        let short_of = |at: Pos2| pos2(at.x - CELL * 0.4, at.y);
        assert_eq!(
            screen.drag(a, past(b)),
            Some(Click::Move {
                index: 0,
                before: None
            })
        );
        assert_eq!(
            screen.drag(b, short_of(a)),
            Some(Click::Move {
                index: 1,
                before: Some(0)
            })
        );
        // One that was only open is kept where it is put among the pinned.
        assert_eq!(
            screen.drag(c, short_of(b)),
            Some(Click::Move {
                index: 2,
                before: Some(1)
            })
        );
        // Carried about among the open ones, or put back where it was, nothing changes.
        assert_eq!(screen.drag(c, past(c)), None);
        assert_eq!(screen.drag(a, short_of(a)), None);
        assert_eq!(
            screen.click(a, PointerButton::Primary),
            Some(Click::Item(0))
        );
    }

    impl Screen {
        /// Where the tiles of the icons are painted in one frame, from the left.
        fn tiles(&mut self) -> Vec<f32> {
            let palette = Mode::Light.palette_with(Accent::Nodalix);
            let mut frame = self.ctx.run_ui(RawInput::default(), |ui| {
                self.view.show(ui, &palette, &self.items, &mut |_, _| None);
            });
            frame.textures_delta.clear();
            let mut tiles: Vec<f32> = frame
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Rect(shape) if shape.rect.size() == vec2(ICON, ICON) => {
                        Some(shape.rect.center().x)
                    }
                    _ => None,
                })
                .collect();
            tiles.sort_by(f32::total_cmp);
            tiles
        }
    }

    #[test]
    fn a_dropped_icon_slides_to_its_place() {
        let mut screen = Screen::new();
        screen.items = vec![item("a", true), item("b", true), item("c", true)];
        screen.frame(Vec::new());
        let [first, second, third] = [0, 1, 2].map(|i| cell(&screen.items, i).center());
        // Let go a little past the middle place.
        screen.drag(first, pos2(second.x + CELL * 0.3, second.y));
        // As the dock does once told: the pins change and the items with them.
        screen.items.swap(0, 1);
        assert!(screen.tiles()[1] > second.x + 1.0);
        for _ in 0..30 {
            screen.tiles();
        }
        assert_eq!(screen.tiles(), [first.x, second.x, third.x]);
    }

    #[test]
    fn a_carried_icon_stops_short_of_the_application_view() {
        let mut screen = Screen::new();
        screen.items = vec![item("a", true), item("b", true)];
        screen.frame(Vec::new());
        let [first, second] = [0, 1].map(|i| cell(&screen.items, i).center());
        screen.frame(vec![Event::PointerMoved(first)]);
        screen.frame(vec![Event::PointerButton {
            pos: first,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        }]);
        let far = pos2(second.x + 3.0 * CELL, second.y);
        screen.frame(vec![Event::PointerMoved(far)]);
        for _ in 0..30 {
            screen.tiles();
        }
        assert_eq!(screen.tiles()[1], second.x);
    }

    #[test]
    fn a_line_parts_the_pinned_from_the_rest() {
        let both = [item("a", true), item("b", false)];
        let only = [item("a", true), item("b", true)];
        assert_eq!(cell(&both, 1).left(), cell(&only, 1).left() + BREAK);
        assert_eq!(cell(&both, 2).left(), cell(&only, 2).left() + BREAK);
        assert_eq!(pill(&[]).width(), CELL + 2.0 * PAD);
        let (width, height) = size(&both);
        assert!(width as f32 >= pill(&both).width() + 2.0 * SIDE);
        assert_eq!(height, 100);
    }
}
