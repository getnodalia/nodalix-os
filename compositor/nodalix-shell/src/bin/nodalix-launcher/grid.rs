// SPDX-License-Identifier: GPL-3.0-or-later
//! The application view: a search field over a grid of icons, driven by pointer or keyboard.

use std::collections::HashMap;

use egui::{
    Align2, Color32, FontId, Key, Modifiers, Rect, ScrollArea, Sense, TextEdit, TextureHandle,
    TextureOptions, Ui, UiBuilder, pos2, text::LayoutJob, vec2,
};
use nodalia_theme::{Palette, for_egui::color};

use nodalix_shell::apps::{self, Entry};

const CELL: egui::Vec2 = vec2(128.0, 120.0);
const ICON: f32 = 64.0;

/// What the person decided on this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Stay,
    Close,
    /// The position of the application in the list.
    Launch(usize),
}

/// Draws an application's icon to the given side, in pixels.
pub type Draw<'a> = dyn FnMut(&Entry, u32) -> Option<Vec<u8>> + 'a;

#[derive(Default)]
pub struct Grid {
    pub query: String,
    selected: usize,
    icons: HashMap<usize, Option<TextureHandle>>,
}

/// How far the arrows ask to move, in cells.
fn arrows(ui: &Ui, columns: usize) -> isize {
    let row = columns as isize;
    ui.input_mut(|input| {
        [
            (Key::ArrowLeft, -1),
            (Key::ArrowRight, 1),
            (Key::ArrowUp, -row),
            (Key::ArrowDown, row),
        ]
        .into_iter()
        .filter(|(key, _)| input.consume_key(Modifiers::NONE, *key))
        .map(|(_, step)| step)
        .sum()
    })
}

impl Grid {
    fn icon(
        &mut self,
        ui: &Ui,
        position: usize,
        entry: &Entry,
        draw: &mut Draw<'_>,
    ) -> Option<&TextureHandle> {
        self.icons
            .entry(position)
            .or_insert_with(|| {
                let side = (ICON * ui.ctx().pixels_per_point()).round() as u32;
                let pixels = draw(entry, side)?;
                let size = [side as usize, side as usize];
                let image = egui::ColorImage::from_rgba_premultiplied(size, &pixels);
                Some(
                    ui.ctx()
                        .load_texture(&entry.name, image, TextureOptions::LINEAR),
                )
            })
            .as_ref()
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        palette: &Palette,
        list: &[Entry],
        draw: &mut Draw<'_>,
    ) -> Outcome {
        let whole = ui.max_rect();
        ui.painter().rect_filled(
            whole,
            0.0,
            color(palette.surface_window).gamma_multiply(0.72),
        );
        let background = ui.interact(whole, ui.scope_id().with("background"), Sense::click());

        let room = (whole.width() - 64.0).clamp(CELL.x, CELL.x * 8.0);
        let columns = (room / CELL.x).floor() as usize;
        // Keys are read before the search field, which would otherwise keep them.
        let step = arrows(ui, columns);
        let (enter, escape) = ui.input_mut(|input| {
            (
                input.consume_key(Modifiers::NONE, Key::Enter),
                input.consume_key(Modifiers::NONE, Key::Escape),
            )
        });

        let search = Rect::from_center_size(
            pos2(whole.center().x, whole.top() + 56.0),
            vec2((whole.width() - 32.0).min(440.0), 32.0),
        );
        let field = TextEdit::singleline(&mut self.query)
            .hint_text("Buscar aplicaciones")
            .desired_width(search.width())
            .margin(vec2(12.0, 8.0));
        let response = ui.put(search, field);
        response.request_focus();
        if response.changed() {
            self.selected = 0;
        }

        let found = apps::matching(list, &self.query);
        if step != 0 && !found.is_empty() {
            let last = found.len() as isize - 1;
            self.selected = (self.selected as isize + step).clamp(0, last) as usize;
        }

        let width = columns as f32 * CELL.x;
        let area = Rect::from_min_max(
            pos2(whole.center().x - width / 2.0, search.bottom() + 24.0),
            pos2(whole.center().x + width / 2.0, whole.bottom() - 16.0),
        );
        let mut outcome = Outcome::Stay;
        if found.is_empty() {
            ui.painter().text(
                pos2(area.center().x, area.top() + 48.0),
                Align2::CENTER_CENTER,
                "Ninguna aplicación se llama así",
                FontId::proportional(14.0),
                color(palette.text_secondary),
            );
        }
        ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
            ScrollArea::vertical().show(ui, |ui| {
                let rows = found.len().div_ceil(columns);
                let (grid, _) =
                    ui.allocate_exact_size(vec2(width, rows as f32 * CELL.y), Sense::hover());
                for (place, &position) in found.iter().enumerate() {
                    let corner = vec2(
                        (place % columns) as f32 * CELL.x,
                        (place / columns) as f32 * CELL.y,
                    );
                    let cell = Rect::from_min_size(grid.min + corner, CELL).shrink(4.0);
                    if place == self.selected && step != 0 {
                        ui.scroll_to_rect(cell, None);
                    }
                    if !ui.is_rect_visible(cell) {
                        continue;
                    }
                    let entry = &list[position];
                    let response = ui.interact(cell, ui.scope_id().with(position), Sense::click());
                    if place == self.selected || response.hovered() {
                        let fill = if place == self.selected {
                            palette.control_bg_pressed
                        } else {
                            palette.control_bg_hover
                        };
                        ui.painter().rect_filled(cell, 12.0, color(fill));
                    }
                    let picture = Rect::from_center_size(
                        pos2(cell.center().x, cell.top() + 8.0 + ICON / 2.0),
                        vec2(ICON, ICON),
                    );
                    match self.icon(ui, position, entry, draw) {
                        Some(texture) => {
                            egui::Image::new(texture).paint_at(ui, picture);
                        }
                        None => {
                            // No icon to show: its first letter on a tile.
                            ui.painter()
                                .rect_filled(picture, 16.0, color(palette.accent_subtle));
                            ui.painter().text(
                                picture.center(),
                                Align2::CENTER_CENTER,
                                entry.name.chars().next().unwrap_or('?'),
                                FontId::proportional(28.0),
                                color(palette.accent_text),
                            );
                        }
                    }
                    let mut name = LayoutJob::simple_singleline(
                        entry.name.clone(),
                        FontId::proportional(13.0),
                        color(palette.text_primary),
                    );
                    name.wrap.max_width = cell.width() - 8.0;
                    name.wrap.max_rows = 1;
                    name.wrap.break_anywhere = true;
                    let name = ui.painter().layout_job(name);
                    let at = pos2(
                        cell.center().x - name.size().x / 2.0,
                        picture.bottom() + 8.0,
                    );
                    ui.painter().galley(at, name, Color32::PLACEHOLDER);
                    if response.clicked() {
                        outcome = Outcome::Launch(position);
                    }
                }
            });
        });

        if outcome != Outcome::Stay {
            return outcome;
        }
        if enter && let Some(&position) = found.get(self.selected) {
            return Outcome::Launch(position);
        }
        if escape {
            if self.query.is_empty() {
                return Outcome::Close;
            }
            self.query.clear();
            self.selected = 0;
            ui.ctx().request_repaint();
        }
        if background.clicked() {
            return Outcome::Close;
        }
        Outcome::Stay
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton, Pos2, RawInput};
    use nodalia_theme::{Accent, Mode};

    fn list() -> Vec<Entry> {
        ["Calculadora", "Notas", "Terminal"]
            .into_iter()
            .map(|name| {
                let text = format!("[Desktop Entry]\nType=Application\nName={name}\nExec=x");
                apps::parse(&text, "es").expect("an application")
            })
            .collect()
    }

    struct Screen {
        ctx: egui::Context,
        grid: Grid,
        list: Vec<Entry>,
    }

    impl Screen {
        fn new() -> Self {
            let mut screen = Self {
                ctx: egui::Context::default(),
                grid: Grid::default(),
                list: list(),
            };
            // The first frame gives the search field the keyboard.
            screen.frame(Vec::new());
            screen
        }

        fn frame(&mut self, events: Vec<Event>) -> Outcome {
            let palette = Mode::Light.palette_with(Accent::Nodalix);
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0))),
                events,
                ..RawInput::default()
            };
            let mut outcome = Outcome::Stay;
            let mut frame = self.ctx.run_ui(input, |ui| {
                outcome = self.grid.show(ui, &palette, &self.list, &mut |_, _| None);
            });
            frame.textures_delta.clear();
            outcome
        }

        fn press(&mut self, key: Key) -> Outcome {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }])
        }
    }

    #[test]
    fn typing_and_enter_opens_what_matches() {
        let mut screen = Screen::new();
        screen.frame(vec![Event::Text("ter".into())]);
        assert_eq!(screen.grid.query, "ter");
        assert_eq!(screen.press(Key::Enter), Outcome::Launch(2));
    }

    #[test]
    fn the_arrows_walk_the_grid_and_stop_at_its_ends() {
        let mut screen = Screen::new();
        for _ in 0..5 {
            screen.press(Key::ArrowRight);
        }
        screen.press(Key::ArrowLeft);
        assert_eq!(screen.press(Key::Enter), Outcome::Launch(1));
    }

    #[test]
    fn escape_clears_the_search_and_then_closes() {
        let mut screen = Screen::new();
        screen.frame(vec![Event::Text("no".into())]);
        assert_eq!(screen.press(Key::Escape), Outcome::Stay);
        assert!(screen.grid.query.is_empty());
        assert_eq!(screen.press(Key::Escape), Outcome::Close);
    }

    #[test]
    fn a_click_on_the_background_closes() {
        let mut screen = Screen::new();
        let at = pos2(8.0, 700.0);
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        screen.frame(vec![Event::PointerMoved(at)]);
        screen.frame(vec![button(true)]);
        assert_eq!(screen.frame(vec![button(false)]), Outcome::Close);
    }
}
