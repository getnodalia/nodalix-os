// SPDX-License-Identifier: GPL-3.0-or-later
//! The application view: a search field over a grid of icons, driven by pointer or keyboard.

use std::collections::HashMap;

use egui::{
    Align2, Color32, FontId, Key, Modifiers, Rect, ScrollArea, Sense, Stroke, TextureHandle,
    TextureOptions, Ui, UiBuilder, pos2, text::LayoutJob, vec2,
};
use nodalia_theme::{Palette, for_egui::color};

use crate::search::Editor;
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
    Reveal(std::path::PathBuf),
    Send(std::path::PathBuf),
    Multitasking,
    Activate(u64),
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

struct Folder {
    name: &'static str,
    entries: Vec<usize>,
}

fn organize(list: &[Entry]) -> Vec<Folder> {
    let mut groups = std::collections::BTreeMap::<_, Vec<usize>>::new();
    for (index, entry) in list.iter().enumerate() {
        groups.entry(entry.folder).or_default().push(index);
    }
    let mut folders: Vec<_> = groups
        .into_iter()
        .map(|(name, entries)| Folder { name, entries })
        .collect();
    folders.sort_by_key(|folder| folder.name == "Otras");
    folders
}

#[derive(Default)]
pub struct Grid {
    pub query: String,
    editor: Option<Editor>,
    /// Numbers are written with a comma, as in Spanish.
    pub comma: bool,
    /// Searching the web is offered.
    pub web: bool,
    selected: usize,
    grouped: bool,
    folder: Option<usize>,
    folders: Vec<Folder>,
    preference: Option<std::path::PathBuf>,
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

    pub fn remember_layout(&mut self) {
        use std::{env, path::PathBuf};
        let root = env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")));
        let Some(root) = root else { return };
        let path = root.join("nodalix/launcher-view");
        self.grouped = std::fs::read_to_string(&path).is_ok_and(|s| s.trim() == "folders");
        self.preference = Some(path);
    }

    fn switch(&mut self, grouped: bool, folder: Option<usize>) {
        if self.grouped != grouped
            && let Some(path) = &self.preference
            && let Some(dir) = path.parent()
        {
            let value = if grouped { "folders" } else { "grid" };
            let saved = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(path, value));
            if let Err(error) = saved {
                tracing::warn!(%error, "could not remember launcher layout");
            }
        }
        self.selected = if grouped && folder.is_none() {
            self.folder.unwrap_or_default()
        } else {
            0
        };
        self.folder = folder;
        self.grouped = grouped;
        self.opened = None;
    }

    fn selector(&mut self, ui: &Ui, palette: &Palette, bar: Rect) {
        let painter = ui.painter();
        if let Some(index) = self.folder {
            let button = ui.interact(bar, ui.scope_id().with("back"), Sense::click());
            let name = self.folders[index].name;
            let label = format!("‹   Carpetas    /    {name}");
            let back = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Backspace));
            if button.hovered() {
                painter.rect_filled(bar, 16.0, color(palette.control_bg_hover));
            }
            painter.text(
                bar.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(14.0),
                color(palette.text_primary),
            );
            if button.clicked() || back {
                self.switch(true, None);
                ui.ctx().request_repaint();
            }
            return;
        }
        let track = bar.shrink(2.0);
        let half = vec2(track.width() * 0.5, track.height());
        painter.rect_filled(bar, 16.0, color(palette.control_bg));
        let id = ui.scope_id().with("folders");
        let slide = nodalix_shell::theme::emphasis(ui.ctx(), id, self.grouped);
        let start = track.min + vec2(half.x * slide, 0.0);
        let thumb = Rect::from_min_size(start, half);
        painter.rect_filled(thumb, 14.0, color(palette.accent_subtle));
        for (grouped, label) in [(false, "Cuadrícula"), (true, "Carpetas")] {
            let offset = if grouped { half.x } else { 0.0 };
            let rect = Rect::from_min_size(track.min + vec2(offset, 0.0), half);
            let button = ui.interact(rect, id.with(grouped), Sense::click());
            let ink = if self.grouped == grouped {
                palette.accent_text
            } else if button.hovered() {
                palette.text_primary
            } else {
                palette.text_secondary
            };
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(13.0),
                color(ink),
            );
            if button.clicked() {
                self.switch(grouped, None);
                ui.ctx().request_repaint();
            }
        }
    }

    fn preview(
        &mut self,
        ui: &Ui,
        area: Rect,
        index: usize,
        list: &[Entry],
        draw: &mut Draw<'_>,
        ink: Color32,
    ) {
        let count = self.folders[index].entries.len().min(4);
        let side = area.width() * if count == 1 { 0.68 } else { 0.39 };
        for place in 0..count {
            let position = self.folders[index].entries[place];
            let column = place % 2;
            let row = place / 2;
            let stride = area.width() * 0.44;
            let center = count == 1 || (count == 3 && place == 2);
            let x = if center { 0.0 } else { column as f32 - 0.5 };
            let y = if count < 3 { 0.0 } else { row as f32 - 0.5 };
            let offset = vec2(x, y) * stride;
            let tile = Rect::from_center_size(area.center() + offset, vec2(side, side));
            let entry = &list[position];
            if let Some(texture) = self.icon(ui, position, entry, draw) {
                egui::Image::new(texture).paint_at(ui, tile);
            } else {
                let initial = entry.name.chars().next().unwrap_or('?');
                ui.painter().text(
                    tile.center(),
                    Align2::CENTER_CENTER,
                    initial,
                    FontId::proportional(side * 0.65),
                    ink,
                );
            }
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
        ui.painter().add(nodalix_shell::theme::material(
            ui.ctx(),
            whole,
            0,
            palette.surface_window,
            nodalix_shell::theme::Finish::Grid,
            1.0,
        ));
        let background = ui.interact(whole, ui.scope_id().with("background"), Sense::click());

        let room = (whole.width() - 64.0).clamp(CELL.x, CELL.x * 8.0);
        let columns = (room / CELL.x).floor() as usize;
        // Keys are read before the search field, which would otherwise keep them.
        let shortcut = ui.input_mut(|input| {
            if input.consume_key(Modifiers::CTRL, Key::Num1) {
                Some(false)
            } else if input.consume_key(Modifiers::CTRL, Key::Num2) {
                Some(true)
            } else {
                None
            }
        });
        if let Some(grouped) = shortcut {
            self.switch(grouped, None);
        }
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
            pos2(whole.center().x, whole.top() + 35.0),
            vec2((whole.width() - 32.0).clamp(1.0, 440.0), 40.0),
        );
        ui.painter()
            .rect_filled(search, 20.0, color(palette.control_bg));
        let input = Rect::from_min_max(search.min + vec2(40.0, 4.0), search.max - vec2(16.0, 4.0));
        let editor = self
            .editor
            .get_or_insert_with(|| Editor::new(&self.query, "Buscar aplicaciones", 14.0));
        let edited = editor.show(ui, input, palette, &mut self.query, "Buscar aplicaciones");
        if edited {
            self.selected = 0;
        }
        let lens = pos2(search.left() + 21.0, search.center().y - 1.0);
        let stroke = Stroke::new(1.6, color(palette.text_secondary));
        ui.painter().circle_stroke(lens, 5.25, stroke);
        ui.painter()
            .line_segment([lens + vec2(3.75, 3.75), lens + vec2(7.5, 7.5)], stroke);

        if self.folders.is_empty() && !list.is_empty() {
            self.folders = organize(list);
        }
        let browsing = self.query.trim().is_empty();
        let selector = Rect::from_center_size(
            pos2(whole.center().x, search.bottom() + 27.0),
            vec2(search.width().min(272.0), 32.0),
        );
        if browsing {
            self.selector(ui, palette, selector);
        }
        let folders = self.grouped && self.folder.is_none() && browsing;
        let now = ui.input(|input| input.time);
        let elapsed = (now - *self.opened.get_or_insert(now)) as f32;
        let duration = ui.ctx().global_style().animation_time;
        let found = if !browsing {
            apps::matching(list, &self.query)
        } else if folders {
            (0..self.folders.len()).collect()
        } else if let Some(index) = self.folder {
            self.folders[index].entries.clone()
        } else {
            (0..list.len()).collect()
        };
        self.selected = self.selected.min(found.len().saturating_sub(1));
        if step != 0 && !found.is_empty() {
            let last = found.len() as isize - 1;
            self.selected = (self.selected as isize + step).clamp(0, last) as usize;
        }

        let columns = columns.min(found.len().max(1));
        let width = columns as f32 * CELL.x;
        let mut outcome = Outcome::Stay;
        // What was typed may be a sum, and may be looked for on the web.
        let typed = self.query.trim().to_owned();
        let result = answer(&typed, self.comma);
        let mut top = if browsing {
            selector.bottom() + 3.0
        } else {
            search.bottom() + 12.0
        };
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
            let scope = (self.grouped, self.folder, browsing);
            let scroll = ScrollArea::vertical().id_salt(scope);
            scroll.show(ui, |ui| {
                let rows = found.len().div_ceil(columns);
                let (grid, _) =
                    ui.allocate_exact_size(vec2(width, rows as f32 * CELL.y), Sense::hover());
                for (place, &position) in found.iter().enumerate() {
                    let corner = vec2(
                        (place % columns) as f32 * CELL.x,
                        (place / columns) as f32 * CELL.y,
                    );
                    let cell = Rect::from_min_size(grid.min + corner, CELL).shrink(4.0);
                    if place == self.selected && (step != 0 || edited) {
                        ui.scroll_to_rect(cell, None);
                    }
                    if !ui.is_rect_visible(cell) {
                        continue;
                    }
                    let id = ui.scope_id().with((scope, position));
                    let response = ui.interact(cell, id, Sense::click());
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
                    let offset = arrival(elapsed, place / columns, duration);
                    if offset > 0.0 {
                        ui.ctx().request_repaint();
                    }
                    let rise = if duration > 0.0 { lit } else { 0.0 };
                    let side = ICON * (1.0 + 0.06 * rise - offset * 0.008);
                    let picture = Rect::from_center_size(
                        pos2(
                            cell.center().x,
                            cell.top() + 8.0 + ICON / 2.0 - 2.0 * rise + offset,
                        ),
                        vec2(side, side),
                    );
                    let label = if folders {
                        // Keep the tab and the icon preview on the same transform as the tile.
                        let tab = Rect::from_min_size(
                            picture.min + vec2(5.0, -2.0),
                            vec2(side * 0.47, 14.0),
                        );
                        ui.painter().rect_filled(
                            tab,
                            7.0,
                            color(palette.accent_default).gamma_multiply(0.55 + 0.28 * lit),
                        );
                        let face = Rect::from_min_max(picture.min + vec2(0.0, 3.0), picture.max);
                        ui.painter().add(nodalix_shell::theme::material(
                            ui.ctx(),
                            face,
                            15,
                            palette.surface_raised,
                            nodalix_shell::theme::Finish::Folder,
                            1.0,
                        ));
                        self.preview(
                            ui,
                            face.shrink(2.0),
                            position,
                            list,
                            draw,
                            color(palette.text_primary),
                        );
                        let folder = &self.folders[position];
                        format!("{} · {}", folder.name, folder.entries.len())
                    } else {
                        let entry = &list[position];
                        if let Some(texture) = self.icon(ui, position, entry, draw) {
                            egui::Image::new(texture).paint_at(ui, picture);
                        } else {
                            let ink = color(palette.accent_subtle);
                            ui.painter().rect_filled(picture, 16.0, ink);
                            ui.painter().text(
                                picture.center(),
                                Align2::CENTER_CENTER,
                                entry.name.chars().next().unwrap_or('?'),
                                FontId::proportional(28.0),
                                color(palette.accent_text),
                            );
                        }
                        entry.name.clone()
                    };
                    let mut name = LayoutJob::simple_singleline(
                        label,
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

        if let Outcome::Launch(index) = outcome
            && folders
        {
            self.switch(true, Some(index));
            ui.ctx().request_repaint();
            return Outcome::Stay;
        }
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
                if folders {
                    self.switch(true, Some(position));
                    ui.ctx().request_repaint();
                    return Outcome::Stay;
                }
                return Outcome::Launch(position);
            }
            if self.web && !typed.is_empty() {
                return Outcome::Search(typed);
            }
        }
        if escape {
            if self.query.is_empty() {
                if self.folder.is_some() {
                    self.switch(true, None);
                    ui.ctx().request_repaint();
                    return Outcome::Stay;
                }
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
    fn wayland_control_and_number_switch_the_focused_grid() {
        let mut screen = Screen::new();
        let shortcut = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers {
                ctrl: true,
                command: true,
                ..Modifiers::NONE
            },
        };
        screen.frame(vec![shortcut(Key::Num2)]);
        assert!(screen.grid.grouped);
        screen.frame(vec![shortcut(Key::Num1)]);
        assert!(!screen.grid.grouped);
        assert!(screen.grid.query.is_empty());
    }

    #[test]
    fn folders_keep_original_launch_indices_and_search_is_global() {
        let mut screen = Screen::new();
        screen.grid.switch(true, None);
        assert_eq!(screen.press(Key::Enter), Outcome::Stay);
        assert_eq!(screen.grid.folder, Some(0));
        assert_eq!(screen.press(Key::ArrowRight), Outcome::Stay);
        assert_eq!(screen.press(Key::Enter), Outcome::Launch(1));
        assert_eq!(screen.press(Key::Escape), Outcome::Stay);
        assert_eq!(screen.grid.folder, None);
        screen.frame(vec![Event::Text("ter".into())]);
        assert_eq!(screen.press(Key::Enter), Outcome::Launch(2));
        screen.press(Key::Escape);
        assert!(screen.grid.grouped);
        assert_eq!(screen.press(Key::Escape), Outcome::Close);
    }

    #[test]
    fn folders_keep_an_app_only_once_even_with_many_categories() {
        let mut items = list();
        items[0].folder = "Utilidades";
        items[1].folder = "Organización";
        let groups = organize(&items);
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].entries, [1]);
        assert_eq!(groups[1].entries, [0]);
        assert_eq!(groups[2].entries, [2]);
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
