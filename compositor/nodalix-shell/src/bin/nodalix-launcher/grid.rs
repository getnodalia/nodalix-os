// SPDX-License-Identifier: GPL-3.0-or-later
//! The application view: a search field over a grid of icons, driven by pointer or keyboard.

use std::collections::HashMap;

use egui::{
    Align2, Color32, FontId, Key, Modifiers, Rect, ScrollArea, Sense, Stroke, StrokeKind, TextEdit,
    TextureHandle, TextureOptions, Ui, UiBuilder, pos2, text::LayoutJob, vec2,
};
use nodalia_theme::{Palette, for_egui::color};

use calculadora_core::{Angle, evaluate, format_number};
use nodalix_shell::apps::{self, Entry};

const CELL: egui::Vec2 = vec2(128.0, 120.0);
const ICON: f32 = 64.0;

/// What the person decided on this frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Stay,
    Close,
    /// The position of the application in the list.
    Launch(usize),
    /// The result of the sum that was typed, to the clipboard.
    Copy(String),
    /// Look on the web for what was typed.
    Search(String),
    Open(std::path::PathBuf),
    Send(std::path::PathBuf),
}

/// Draws an application's icon to the given side, in pixels.
pub type Draw<'a> = dyn FnMut(&Entry, u32) -> Option<Vec<u8>> + 'a;

/// What a typed sum comes to, or nothing if what was typed is not one: a number alone, a word
/// or half a sum are not.
pub fn answer(query: &str, comma: bool) -> Option<String> {
    let asks = query.contains(['+', '-', '*', '×', 'x', '/', '÷', '^', '%', '!', '√', '(']);
    if !asks || !query.contains(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let value = evaluate(query, Angle::Degrees, 0.0).ok()?;
    Some(format_number(value, comma))
}

/// A row across the view, for what is not an application.
fn row(ui: &mut Ui, palette: &Palette, area: Rect, marked: bool, words: &str, hint: &str) -> bool {
    let response = ui.interact(area, ui.scope_id().with(hint), Sense::click());
    let fill = if marked {
        palette.control_bg_pressed
    } else if response.hovered() {
        palette.control_bg_hover
    } else {
        palette.control_bg
    };
    ui.painter().rect_filled(area, 10.0, color(fill));
    // What is too long ends in dots, short of the hint.
    let mut job = LayoutJob::simple_singleline(
        words.to_owned(),
        FontId::proportional(14.0),
        color(palette.text_primary),
    );
    job.wrap.max_width = area.width() - 112.0;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let text = ui.painter().layout_job(job);
    ui.painter().galley(
        pos2(area.left() + 14.0, area.center().y - text.size().y / 2.0),
        text,
        Color32::PLACEHOLDER,
    );
    ui.painter().text(
        pos2(area.right() - 14.0, area.center().y),
        Align2::RIGHT_CENTER,
        hint,
        FontId::proportional(12.0),
        color(palette.text_secondary),
    );
    response.clicked()
}

#[derive(Default)]
pub struct Grid {
    pub query: String,
    /// Numbers are written with a comma, as in Spanish.
    pub comma: bool,
    /// Searching the web is offered.
    pub web: bool,
    selected: usize,
    icons: HashMap<usize, Option<TextureHandle>>,
    scale: u32,
    opened: Option<f64>,
}

/// A short stagger across the first rows, bounded even for very large app lists.
/// Text and images move together. Pointer and keyboard targets stay in place.
fn arrival(elapsed: f32, row: usize, duration: f32) -> f32 {
    if duration <= 0.0 {
        return 0.0;
    }
    let delay = row.min(4) as f32 * 0.014;
    let t = ((elapsed - delay) / duration.clamp(0.12, 0.21)).clamp(0.0, 1.0);
    9.0 * (1.0 - t).powi(3)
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
    pub fn refresh_icons(&mut self) {
        self.icons.clear();
    }

    pub fn new(comma: bool, web: bool) -> Self {
        Self {
            comma,
            web,
            ..Self::default()
        }
    }

    pub fn icon(
        &mut self,
        ui: &Ui,
        position: usize,
        entry: &Entry,
        draw: &mut Draw<'_>,
    ) -> Option<&TextureHandle> {
        self.icons
            .entry(position)
            .or_insert_with(|| {
                let side = (ICON * 1.06 * ui.ctx().pixels_per_point()).ceil() as u32;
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
        let scale = ui.ctx().pixels_per_point().to_bits();
        if self.scale != scale {
            self.refresh_icons();
            self.scale = scale;
        }
        let whole = ui.max_rect();
        ui.painter().rect_filled(
            whole,
            0.0,
            nodalix_shell::theme::glass(palette.surface_window, 0.57),
        );
        let background = ui.interact(whole, ui.scope_id().with("background"), Sense::click());

        let room = (whole.width() - 64.0).clamp(CELL.x, CELL.x * 8.0);
        let columns = (room / CELL.x).floor() as usize;
        // Keys are read before the search field, which would otherwise keep them.
        let mut step = arrows(ui, columns);
        let page = ((whole.height() - 112.0) / CELL.y).floor().max(1.0) as isize * columns as isize;
        ui.input_mut(|input| {
            if input.consume_key(Modifiers::NONE, Key::PageDown) {
                step = page;
            }
            if input.consume_key(Modifiers::NONE, Key::PageUp) {
                step = -page;
            }
        });
        let (to_web, enter, escape) = ui.input_mut(|input| {
            (
                input.consume_key(Modifiers::CTRL, Key::Enter),
                input.consume_key(Modifiers::NONE, Key::Enter),
                input.consume_key(Modifiers::NONE, Key::Escape),
            )
        });

        let search = Rect::from_center_size(
            pos2(whole.center().x, whole.top() + 56.0),
            vec2((whole.width() - 32.0).clamp(1.0, 440.0), 40.0),
        );
        let field = TextEdit::singleline(&mut self.query)
            .hint_text("Buscar aplicaciones")
            .desired_width(search.width())
            .margin(egui::Margin {
                left: 40,
                right: 16,
                top: 12,
                bottom: 12,
            });
        let response = ui.put(search, field);
        response.request_focus();
        let bounds = response.rect;
        let lens = pos2(bounds.left() + 21.0, bounds.center().y - 1.0);
        let stroke = Stroke::new(1.6, color(palette.text_secondary));
        ui.painter().circle_stroke(lens, 5.25, stroke);
        ui.painter()
            .line_segment([lens + vec2(3.75, 3.75), lens + vec2(7.5, 7.5)], stroke);
        ui.painter().rect_stroke(
            bounds,
            bounds.height() / 2.0,
            Stroke::new(1.0, color(palette.border_default)),
            StrokeKind::Inside,
        );
        if response.changed() {
            self.selected = 0;
        }

        let now = ui.input(|input| input.time);
        let elapsed = (now - *self.opened.get_or_insert(now)) as f32;
        let duration = ui.ctx().global_style().animation_time;
        let found = apps::matching(list, &self.query);
        if step != 0 && !found.is_empty() {
            let last = found.len() as isize - 1;
            self.selected = (self.selected as isize + step).clamp(0, last) as usize;
        }

        let width = columns as f32 * CELL.x;
        let mut outcome = Outcome::Stay;
        // What was typed may be a sum, and may be looked for on the web.
        let typed = self.query.trim().to_owned();
        let result = answer(&typed, self.comma);
        let mut top = search.bottom() + 12.0;
        let mut under = |height: f32| {
            let area = Rect::from_center_size(
                pos2(whole.center().x, top + height / 2.0),
                vec2(search.width(), height),
            );
            top += height + 8.0;
            area
        };
        if let Some(result) = &result {
            let words = format!("= {result}");
            if row(ui, palette, under(40.0), true, &words, "Intro copia") {
                outcome = Outcome::Copy(result.clone());
            }
        }
        if self.web && !typed.is_empty() {
            let words = format!("Buscar «{typed}» en la web");
            let next = found.is_empty() && result.is_none();
            let hint = if next { "Intro" } else { "Ctrl+Intro" };
            if row(ui, palette, under(36.0), next, &words, hint) {
                outcome = Outcome::Search(typed.clone());
            }
        }
        let area = Rect::from_min_max(
            pos2(whole.center().x - width / 2.0, top + 12.0),
            pos2(whole.center().x + width / 2.0, whole.bottom() - 16.0),
        );
        if found.is_empty() && result.is_none() {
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
                    if place == self.selected && (step != 0 || response.changed()) {
                        ui.scroll_to_rect(cell, None);
                    }
                    if !ui.is_rect_visible(cell) {
                        continue;
                    }
                    let entry = &list[position];
                    let response = ui.interact(cell, ui.scope_id().with(position), Sense::click());
                    let selected = place == self.selected && result.is_none();
                    let lit = nodalix_shell::theme::emphasis(
                        ui.ctx(),
                        response.id,
                        selected || response.hovered(),
                    );
                    if lit > 0.0 {
                        let fill = if selected {
                            palette.accent_subtle
                        } else {
                            palette.control_bg_hover
                        };
                        ui.painter()
                            .rect_filled(cell, 18.0, color(fill).gamma_multiply(lit));
                    }
                    if selected {
                        ui.painter().rect_stroke(
                            cell,
                            18.0,
                            Stroke::new(1.0, color(palette.accent_default).gamma_multiply(0.65)),
                            StrokeKind::Inside,
                        );
                    }
                    let offset = arrival(elapsed, place / columns, duration);
                    if offset > 0.0 {
                        ui.ctx().request_repaint();
                    }
                    let rise = if duration > 0.0 { lit } else { 0.0 };
                    let side = ICON * (1.0 + 0.06 * rise);
                    let picture = Rect::from_center_size(
                        pos2(
                            cell.center().x,
                            cell.top() + 8.0 + ICON / 2.0 - 2.0 * rise + offset,
                        ),
                        vec2(side, side),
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
                        cell.top() + ICON + 16.0 + offset,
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
        if to_web && self.web && !typed.is_empty() {
            return Outcome::Search(typed);
        }
        if enter {
            if let Some(result) = result {
                return Outcome::Copy(result);
            }
            if let Some(&position) = found.get(self.selected) {
                return Outcome::Launch(position);
            }
            if self.web && !typed.is_empty() {
                return Outcome::Search(typed);
            }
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
    fn arrival_stops_on_every_row_and_never_plays_with_motion_disabled() {
        for row in [0, 1, 2, 3, 4, 99, usize::MAX] {
            assert_eq!(arrival(0.0, row, 0.0), 0.0);
            for hz in [60, 90, 120, 144] {
                let mut last = 9.0;
                for frame in 0..=hz / 3 {
                    let y = arrival(frame as f32 / hz as f32, row, 0.18);
                    assert!((0.0..=last).contains(&y));
                    last = y;
                }
                assert_eq!(last, 0.0);
            }
        }
    }

    #[test]
    fn style_refresh_preserves_filter_and_keyboard_selection() {
        let mut screen = Screen::new();
        screen.frame(vec![Event::Text("a".into())]);
        screen.press(Key::ArrowRight);
        let selected = screen.grid.selected;
        assert!(selected > 0 && !screen.grid.icons.is_empty());
        screen.grid.refresh_icons();
        assert!(screen.grid.icons.is_empty());
        assert_eq!(screen.grid.query, "a");
        assert_eq!(screen.grid.selected, selected);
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
    fn pages_follow_screen_capacity_and_a_new_query_resets_the_cursor() {
        let mut screen = Screen::new();
        screen.list = (0..40).flat_map(|_| list()).collect();
        screen.press(Key::PageDown);
        assert_eq!(screen.grid.selected, 40);
        screen.press(Key::PageUp);
        assert_eq!(screen.grid.selected, 0);
        screen.press(Key::PageDown);
        screen.frame(vec![Event::Text("ter".into())]);
        assert_eq!(screen.grid.selected, 0);
        assert_eq!(screen.press(Key::Enter), Outcome::Launch(2));
    }

    #[test]
    fn a_sum_is_answered_and_enter_copies_it() {
        let mut screen = Screen::new();
        screen.grid.comma = true;
        screen.frame(vec![Event::Text("2,5*4+1".into())]);
        assert_eq!(screen.press(Key::Enter), Outcome::Copy("11".into()));
    }

    #[test]
    fn only_sums_are_answered() {
        assert_eq!(answer("10/4", true).as_deref(), Some("2,5"));
        assert_eq!(answer("10/4", false).as_deref(), Some("2.5"));
        assert_eq!(answer("√16", true).as_deref(), Some("4"));
        for not_a_sum in ["2027", "7-zip", "terminal", "", "1/0", "3+"] {
            assert_eq!(answer(not_a_sum, true), None, "{not_a_sum}");
        }
    }

    #[test]
    fn what_no_application_is_called_is_looked_for_on_the_web() {
        let mut screen = Screen::new();
        screen.grid.web = true;
        screen.frame(vec![Event::Text(" vuelos a Lisboa ".into())]);
        assert_eq!(
            screen.press(Key::Enter),
            Outcome::Search("vuelos a Lisboa".into())
        );
    }

    #[test]
    fn control_and_enter_search_the_web_past_an_application() {
        let mut screen = Screen::new();
        screen.grid.web = true;
        screen.frame(vec![Event::Text("notas".into())]);
        let outcome = screen.frame(vec![Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::CTRL,
        }]);
        assert_eq!(outcome, Outcome::Search("notas".into()));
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
