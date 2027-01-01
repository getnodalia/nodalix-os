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
use nodalix_shell::motion::Glide;

pub(super) const CELL: egui::Vec2 = vec2(128.0, 120.0);
const ICON: f32 = 64.0;

/// What the person decided on this frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Stay,
    Close,
    /// The position of the application in the list.
    Launch(usize),
    /// Change one favourite without launching it or dismissing the grid.
    Pin(usize, bool),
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

// Defer tessellation to the shared painter. Creating a Mesh here would
// allocate separate vertex and index buffers for every icon in every frame.
fn paint_icon(ui: &Ui, area: Rect, texture: &TextureHandle) {
    let uv = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
    let image = egui::epaint::RectShape::filled(area, 0, Color32::WHITE);
    ui.painter()
        .add(egui::Shape::Rect(image.with_texture(texture.id(), uv)));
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
    dock: bool,
    pins: Vec<usize>,
    ready: bool,
    saving: bool,
    failed: bool,
    results: Results,
    focus: Glide<egui::Vec2>,
    down: Option<Target>,
    lifts: Vec<Lift>,
    tab: Glide<egui::Vec2>,
    icons: HashMap<usize, (u64, Option<TextureHandle>)>,
    swept: u64,
    scale: u32,
    opened: Option<f64>,
}

/// A held click belongs to one app (or folder) and one action, even if a
/// reply, a key or a scroll changes the contents under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    Open(usize),
    Folder(usize),
    Pin(usize),
}

fn pin_rect(cell: Rect) -> Rect {
    Rect::from_center_size(cell.right_top() + vec2(-15., 15.), vec2(27., 27.))
}

// Only the selected, hovered and recently released icons need a timeline.
// Drop finished lifts rather than retaining animation state per catalogue entry.
type Lift = (usize, Glide<f32>);

fn lift(lifts: &mut Vec<Lift>, place: usize, active: bool, now: f64, duration: f32) -> (f32, bool) {
    if duration <= 0. {
        return (f32::from(active), false);
    }
    let index = if let Some(i) = lifts.iter().position(|(id, _)| *id == place) {
        i
    } else if active {
        let mut glide = Glide::default();
        glide.sample(0., now, 0.);
        lifts.push((place, glide));
        lifts.len() - 1
    } else {
        return (0., false);
    };
    let point = lifts[index].1.sample(f32::from(active), now, duration);
    if !active && !point.1 {
        lifts.swap_remove(index);
    }
    point
}

// The catalogue is immutable for the lifetime of a launcher. Retain only
// the current query. Never assemble an index vector for the unfiltered grid.
#[derive(Default)]
struct Results {
    query: String,
    matches: Vec<usize>,
    sum: Option<String>,
    comma: bool,
    count: usize,
}

impl Results {
    fn update(&mut self, list: &[Entry], text: &str, comma: bool) -> bool {
        if self.query == text && self.count == list.len() && self.comma == comma {
            return false;
        }
        self.count = list.len();
        self.comma = comma;
        self.query.clear();
        self.query.push_str(text);
        if text.is_empty() {
            self.matches.clear();
            self.sum = None;
        } else {
            self.matches = apps::matching(list, text);
            self.sum = answer(text, comma);
        }
        true
    }
}

fn visible(grid: Rect, clip: Rect, columns: usize, total: usize) -> std::ops::Range<usize> {
    let first = ((clip.top() - grid.top()) / CELL.y).floor().max(0.) as usize;
    let end = ((clip.bottom() - grid.top()) / CELL.y).ceil().max(0.) as usize;
    first.saturating_mul(columns).min(total)..end.saturating_mul(columns).min(total)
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

    pub fn set_pins(&mut self, list: &[Entry], pins: Option<Vec<String>>) {
        self.ready = true;
        self.saving = false;
        self.failed = pins.is_none();
        if let Some(ids) = pins {
            self.pins.clear();
            for id in ids {
                if let Some(position) = list.iter().position(|app| app.id == id)
                    && !self.pins.contains(&position)
                {
                    self.pins.push(position);
                }
            }
        }
    }

    fn pin(&mut self, position: usize) -> Outcome {
        if !self.ready || self.saving {
            return Outcome::Stay;
        }
        self.saving = true;
        self.failed = false;
        Outcome::Pin(position, !self.pins.contains(&position))
    }

    fn select_tab(&mut self, index: usize) {
        self.query.clear();
        if index == 2 {
            self.dock = true;
            self.selected = 0;
            self.folder = None;
            self.opened = None;
            self.focus = Glide::default();
        } else {
            self.switch(index == 1, None);
        }
    }

    fn switch(&mut self, grouped: bool, folder: Option<usize>) {
        self.dock = false;
        self.focus = Glide::default();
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
        let track = bar.shrink(3.);
        let width = track.width() / 3.;
        let size = vec2(width, track.height());
        painter.rect_filled(bar, 18., color(palette.control_bg));
        let id = ui.scope_id().with("view");
        let active = if self.dock {
            2
        } else {
            usize::from(self.grouped)
        };
        let x = self.tab.at(ui, vec2(active as f32, 0.)).x * width;
        let thumb = Rect::from_min_size(track.min + vec2(x, 0.), size);
        let raised = color(palette.surface_raised);
        let fill = if raised.r() < 128 {
            raised.lerp_to_gamma(Color32::WHITE, 0.13)
        } else {
            raised
        };
        painter.rect_filled(thumb, 15., fill);
        for (index, label) in ["Todas", "Carpetas", "Dock"].iter().enumerate() {
            let rect = Rect::from_min_size(track.min + vec2(width * index as f32, 0.), size);
            let button = ui.interact(rect, id.with(index), Sense::click());
            let ink = if active == index {
                palette.accent_text
            } else if button.hovered() {
                palette.text_primary
            } else {
                palette.text_secondary
            };
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                *label,
                FontId::proportional(13.),
                color(ink),
            );
            if button.clicked() && active != index {
                self.select_tab(index);
                ui.ctx().request_repaint();
            }
        }
    }

    fn pin_control(
        &self,
        ui: &Ui,
        palette: &Palette,
        cell: Rect,
        position: usize,
        over: bool,
        hot: bool,
    ) {
        if !self.ready {
            return;
        }
        let pinned = self.pins.contains(&position);
        if !over {
            if pinned && (!self.dock || !self.query.trim().is_empty()) {
                ui.painter().circle_filled(
                    cell.center_bottom() - vec2(0., 7.),
                    2.4,
                    color(palette.accent_default),
                );
            }
            return;
        }
        let at = pin_rect(cell).center();
        let ink = if hot {
            palette.accent_text
        } else {
            palette.text_secondary
        };
        let fill = if hot {
            palette.accent_subtle
        } else {
            palette.control_bg
        };
        ui.painter().circle_filled(at, 10.5, color(fill));
        let stroke = Stroke::new(1.6, color(ink));
        for d in [vec2(4.5, 0.), vec2(0., 4.5)]
            .into_iter()
            .take(if pinned { 1 } else { 2 })
        {
            ui.painter().line_segment([at - d, at + d], stroke);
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
                paint_icon(ui, tile, texture);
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
        let frame = ui.ctx().cumulative_frame_nr();
        let side = (ICON * 1.06 * ui.ctx().pixels_per_point()).ceil() as u32;
        // A 4 MiB target for cached RGBA icons. Keep the whole live viewport
        // even at high DPI. Sweep once per frame at most, never mid-scroll
        // between two uses of the same icon.
        let budget = (1024 * 1024 / (side.max(1) as usize).pow(2)).clamp(32, 192);
        if self.icons.len() > budget && self.swept != frame {
            self.icons
                .retain(|_, (used, _)| *used >= frame.saturating_sub(1));
            self.swept = frame;
        }
        let (used, icon) = self.icons.entry(position).or_insert_with(|| {
            let texture = draw(entry, side).map(|pixels| {
                let size = [side as usize, side as usize];
                let image = egui::ColorImage::from_rgba_premultiplied(size, &pixels);
                ui.ctx()
                    .load_texture(&entry.name, image, TextureOptions::LINEAR)
            });
            (frame, texture)
        });
        *used = frame;
        icon.as_ref()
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

        let room = (whole.width() - 32.0).clamp(CELL.x, CELL.x * 8.0);
        let columns = (room / CELL.x).floor() as usize;
        // Keys are read before the search field, which would otherwise keep them.
        let shortcut = ui.input_mut(|input| {
            if input.consume_key(Modifiers::CTRL, Key::Num1) {
                Some(0)
            } else if input.consume_key(Modifiers::CTRL, Key::Num2) {
                Some(1)
            } else if input.consume_key(Modifiers::CTRL, Key::Num3) {
                Some(2)
            } else {
                None
            }
        });
        if let Some(tab) = shortcut {
            self.select_tab(tab);
        }
        let pin_key = ui.input_mut(|input| {
            let held = input.events.iter().any(|e| {
                matches!(
                    e,
                    egui::Event::Key {
                        key: Key::D,
                        repeat: true,
                        ..
                    }
                )
            });
            input.consume_key(Modifiers::CTRL, Key::D) && !held
        });
        let (first, last) = if self.query.is_empty() {
            ui.input_mut(|input| {
                (
                    input.consume_key(Modifiers::NONE, Key::Home),
                    input.consume_key(Modifiers::NONE, Key::End),
                )
            })
        } else {
            (false, false)
        };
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
            pos2(whole.center().x, whole.top() + 42.0),
            vec2((whole.width() - 32.0).clamp(1.0, 452.0), 44.0),
        );
        ui.painter().rect_filled(
            search,
            22.0,
            color(palette.surface_panel).gamma_multiply(0.91),
        );
        let mut cleared = false;
        if !self.query.is_empty() {
            let at = search.right_center() - vec2(22., 0.);
            let button = ui.interact(
                Rect::from_center_size(at, vec2(34., 34.)),
                ui.scope_id().with("clear-query"),
                Sense::click(),
            );
            let ink = color(if button.hovered() {
                palette.text_primary
            } else {
                palette.text_secondary
            });
            ui.painter()
                .circle_filled(at, 9., color(palette.control_bg_pressed));
            for d in [vec2(3.2, 3.2), vec2(3.2, -3.2)] {
                ui.painter()
                    .line_segment([at - d, at + d], Stroke::new(1.4, ink));
            }
            if button.clicked() {
                self.query.clear();
                cleared = true;
            }
        }
        let input = Rect::from_min_max(search.min + vec2(42.0, 6.0), search.max - vec2(42.0, 6.0));
        let editor = self
            .editor
            .get_or_insert_with(|| Editor::new(&self.query, "Buscar aplicaciones", 14.0));
        let edited =
            editor.show(ui, input, palette, &mut self.query, "Buscar aplicaciones") || cleared;
        if edited || step != 0 || first || last || shortcut.is_some() {
            self.failed = false;
        }
        if edited {
            self.focus = Glide::default();
            self.selected = 0;
        }
        let lens = pos2(search.left() + 21.0, search.center().y - 1.0);
        let stroke = Stroke::new(1.6, color(palette.text_secondary));
        ui.painter().circle_stroke(lens, 5.25, stroke);
        ui.painter()
            .line_segment([lens + vec2(3.75, 3.75), lens + vec2(7.5, 7.5)], stroke);

        if self.results.count != list.len() {
            self.pins.retain(|i| *i < list.len());
            self.folders.clear();
            self.folder = None;
            self.refresh_icons();
        }
        let changed = self.results.update(list, self.query.trim(), self.comma);
        let browsing = self.query.trim().is_empty();
        let selector = Rect::from_center_size(
            pos2(whole.center().x, search.bottom() + 30.0),
            vec2(search.width().min(324.0), 36.0),
        );
        if browsing {
            self.selector(ui, palette, selector);
        }
        let dock = self.dock && browsing;
        let folders = !dock && self.grouped && self.folder.is_none() && browsing;
        if folders && self.folders.is_empty() && !list.is_empty() {
            self.folders = organize(list);
        }
        let now = ui.input(|input| input.time);
        let elapsed = (now - *self.opened.get_or_insert(now)) as f32;
        let duration = ui.ctx().global_style().animation_time;
        let count = if !browsing {
            self.results.matches.len()
        } else if dock {
            self.pins.len()
        } else if folders {
            self.folders.len()
        } else if let Some(index) = self.folder {
            self.folders[index].entries.len()
        } else {
            list.len()
        };
        let position_at = |grid: &Self, slot: usize| {
            if !browsing {
                grid.results.matches[slot]
            } else if dock {
                grid.pins[slot]
            } else if let Some(index) = grid.folder {
                grid.folders[index].entries[slot]
            } else {
                slot
            }
        };
        let end = count.saturating_sub(1);
        self.selected = self.selected.min(end).saturating_add_signed(step).min(end);
        if first {
            self.selected = 0;
        }
        if last {
            self.selected = end;
        }
        let columns = columns.min(count.max(1));
        let width = columns as f32 * CELL.x;
        let mut outcome = Outcome::Stay;
        let typed = self.query.trim();
        let result = &self.results.sum;
        let selection =
            (count > 0 && !folders && result.is_none()).then(|| position_at(self, self.selected));
        let can_pin = self.ready && !self.saving && selection.is_some();
        let footer = whole.height() >= 410.
            && whole.width() >= 325.
            && (can_pin || self.failed || self.saving);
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
        if let Some(result) = result {
            let words = format!("= {result}");
            if row(ui, palette, under(40.0), true, &words, "Intro copia") {
                outcome = Outcome::Copy(result.clone());
            }
        }
        if self.web && !typed.is_empty() {
            let words = format!("Buscar «{typed}» en la web");
            let next = count == 0 && result.is_none();
            let hint = if next { "Intro" } else { "Ctrl+Intro" };
            if row(ui, palette, under(36.0), next, &words, hint) {
                outcome = Outcome::Search(typed.to_owned());
            }
        }
        let area = Rect::from_min_max(
            pos2(whole.center().x - width / 2.0, top + 12.0),
            pos2(
                whole.center().x + width / 2.0,
                whole.bottom() - if footer { 60. } else { 16. },
            ),
        );
        if count == 0 && result.is_none() {
            ui.painter().text(
                pos2(area.center().x, area.top() + 48.0),
                Align2::CENTER_CENTER,
                if dock && !self.ready {
                    "Cargando el dock…"
                } else if dock {
                    "Fija aplicaciones desde Todas con Ctrl+D"
                } else {
                    "Ninguna aplicación se llama así"
                },
                FontId::proportional(14.0),
                color(palette.text_secondary),
            );
        }
        let mut toggle = pin_key && can_pin;
        if footer {
            let rect = Rect::from_center_size(
                pos2(whole.center().x, whole.bottom() - 31.),
                vec2(228., 36.),
            );
            let hit = ui.interact(
                rect,
                ui.scope_id().with(("dock-action", selection)),
                Sense::click(),
            );
            let hot = hit.hovered() && can_pin;
            let title = if self.saving {
                "Guardando…"
            } else if self.failed {
                "No se pudo actualizar el dock"
            } else if selection.is_some_and(|i| self.pins.contains(&i)) {
                "Quitar del dock"
            } else {
                "Fijar en el dock"
            };
            ui.painter().rect_filled(
                rect,
                18.,
                color(if hot {
                    palette.control_bg_hover
                } else {
                    palette.control_bg
                }),
            );
            toggle |= hit.clicked() && can_pin;
            if can_pin && !self.failed {
                ui.painter().text(
                    rect.center() - vec2(29., 0.),
                    Align2::CENTER_CENTER,
                    title,
                    FontId::proportional(13.),
                    color(palette.text_primary),
                );
                let key =
                    Rect::from_center_size(rect.right_center() - vec2(41., 0.), vec2(60., 22.));
                ui.painter()
                    .rect_filled(key, 7., color(palette.surface_raised));
                ui.painter().text(
                    key.center(),
                    Align2::CENTER_CENTER,
                    "Ctrl + D",
                    FontId::proportional(12.),
                    color(palette.text_secondary),
                );
            } else {
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    title,
                    FontId::proportional(13.),
                    color(palette.text_secondary),
                );
            }
        }
        let mut pin_clicked = None;
        if duration <= 0. || changed || elapsed == 0. {
            self.lifts.clear();
        }
        let mut clicked = None;
        let has_sum = result.is_some();
        let moved = step != 0 || first || last || edited || changed || elapsed == 0.;
        if first || last || step.unsigned_abs() > columns {
            self.focus = Glide::default();
        }
        let scope = (self.grouped, self.folder, browsing, self.dock);
        // Editor focus passes change auto-ids. The pointer target has a
        // stable identity across presses, releases and asynchronous replies.
        let hit_id = ui.scope_id().with(("launcher-grid", scope));
        ui.scope_builder(UiBuilder::new().id_salt("catalogue").max_rect(area), |ui| {
            let scroll = ScrollArea::vertical().id_salt(scope);
            scroll.show(ui, |ui| {
                let rows = count.div_ceil(columns);
                let (grid, _) =
                    ui.allocate_exact_size(vec2(width, rows as f32 * CELL.y), Sense::hover());
                let response = ui.interact(grid, hit_id, Sense::click());
                let (pointer, press) =
                    ui.input(|i| (i.pointer.interact_pos(), i.pointer.primary_pressed()));
                let pointer = pointer.filter(|_| response.contains_pointer());
                if press {
                    self.down = None;
                }
                let origin = |place: usize| {
                    vec2(
                        (place % columns) as f32 * CELL.x,
                        (place / columns) as f32 * CELL.y,
                    )
                };
                let highlight = |corner| Rect::from_min_size(grid.min + corner, CELL).shrink(4.);
                let target = origin(self.selected);
                if moved && count > 0 {
                    if duration <= 0. || first || last || changed {
                        ui.scroll_to_rect_animation(
                            highlight(target),
                            None,
                            egui::style::ScrollAnimation::none(),
                        );
                    } else {
                        ui.scroll_to_rect(highlight(target), None);
                    }
                }
                if !has_sum && count > 0 {
                    let at = self.focus.at(ui, target);
                    let rect = highlight(at);
                    if ui.is_rect_visible(rect) {
                        ui.painter().rect_filled(
                            rect,
                            20.,
                            nodalix_shell::theme::glass(palette.accent_subtle, 0.72),
                        );
                        ui.painter().rect_stroke(
                            rect,
                            20.,
                            Stroke::new(1., color(palette.accent_default).gamma_multiply(0.38)),
                            egui::StrokeKind::Inside,
                        );
                    }
                }
                let range = visible(grid, ui.clip_rect(), columns, count);
                if !range.is_empty() && arrival(elapsed, (range.end - 1) / columns, duration) > 0. {
                    ui.ctx().request_repaint();
                }
                self.lifts.retain(|(n, _)| range.contains(n));
                let mut animating = false;
                for place in range {
                    let position = position_at(self, place);
                    let cell = highlight(origin(place));
                    if !ui.is_rect_visible(cell) {
                        continue;
                    }
                    let over = pointer.is_some_and(|p| cell.contains(p));
                    let pin = over
                        && !folders
                        && self.ready
                        && pointer.is_some_and(|p| pin_rect(cell).contains(p));
                    if over {
                        let target = if folders {
                            Target::Folder(position)
                        } else if pin {
                            Target::Pin(position)
                        } else {
                            Target::Open(position)
                        };
                        if press {
                            self.down = Some(target);
                        }
                        if response.clicked() && self.down == Some(target) {
                            if pin {
                                pin_clicked = Some(position);
                            } else {
                                clicked = Some(position);
                            }
                        }
                    }
                    let selected = place == self.selected && !has_sum;
                    let (lit, moving) =
                        lift(&mut self.lifts, place, selected || over, now, duration);
                    animating |= moving;
                    if !selected && lit > 0. {
                        ui.painter().rect_filled(
                            cell,
                            20.,
                            color(palette.control_bg_hover).gamma_multiply(lit),
                        );
                    }
                    let offset = arrival(elapsed, place / columns, duration);

                    let rise = if duration > 0.0 { lit } else { 0.0 };
                    let pressed =
                        duration > 0. && over && !pin && response.is_pointer_button_down_on();
                    let side = ICON
                        * (1.0 + 0.06 * rise - offset * 0.008 - if pressed { 0.07 } else { 0. });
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
                            paint_icon(ui, picture, texture);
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
                    if !folders {
                        self.pin_control(ui, palette, cell, position, over, pin);
                    }
                }
                if animating {
                    ui.ctx().request_repaint();
                }
            });
        });

        if let Some(position) = pin_clicked.or_else(|| selection.filter(|_| toggle)) {
            ui.ctx().request_repaint();
            return self.pin(position);
        }
        if let Some(position) = clicked {
            outcome = Outcome::Launch(position);
        }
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
        let typed = self.query.trim();
        let result = &self.results.sum;
        if to_web && self.web && !typed.is_empty() {
            return Outcome::Search(typed.to_owned());
        }
        if enter {
            if let Some(result) = result {
                return Outcome::Copy(result.clone());
            }
            if count > 0 {
                let position = position_at(self, self.selected);
                if folders {
                    self.switch(true, Some(position));
                    ui.ctx().request_repaint();
                    return Outcome::Stay;
                }
                return Outcome::Launch(position);
            }
            if self.web && !typed.is_empty() {
                return Outcome::Search(typed.to_owned());
            }
        }
        if escape {
            if self.query.is_empty() {
                if self.dock {
                    self.switch(self.grouped, None);
                    ui.ctx().request_repaint();
                    return Outcome::Stay;
                }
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
    impl Screen {
        fn dock(&mut self, ids: &[&str]) {
            for app in &mut self.list {
                app.id.clone_from(&app.name);
            }
            self.grid.set_pins(
                &self.list,
                Some(ids.iter().map(|s| s.to_string()).collect()),
            );
            self.frame(vec![]);
        }

        fn control(&mut self, key: Key, repeat: bool) -> Outcome {
            let event = |pressed| Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat,
                modifiers: Modifiers {
                    ctrl: true,
                    command: true,
                    ..Modifiers::NONE
                },
            };
            self.frame(vec![event(true), event(false)])
        }

        fn click(&mut self, at: Pos2) -> Outcome {
            let button = |pressed| Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(at), button(true)]);
            self.frame(vec![button(false)])
        }
    }

    #[test]
    fn favourites_keep_dock_order_and_global_search_restores_the_tab() {
        let mut screen = Screen::new();
        screen.dock(&["Terminal", "unavailable", "Notas", "Terminal"]);
        assert_eq!(screen.grid.pins, [2, 1]);
        assert_eq!(screen.control(Key::Num3, false), Outcome::Stay);
        assert!(screen.grid.dock);
        assert_eq!(screen.press(Key::Enter), Outcome::Launch(2));
        screen.frame(vec![Event::Text("calc".into())]);
        assert_eq!(screen.press(Key::Enter), Outcome::Launch(0));
        assert_eq!(screen.control(Key::D, false), Outcome::Pin(0, true));
        assert_eq!(screen.control(Key::D, false), Outcome::Stay);
        screen.dock(&["Terminal", "Notas", "Calculadora"]);
        assert_eq!(screen.click(pos2(844., 42.)), Outcome::Stay);
        assert!(screen.grid.query.is_empty() && screen.grid.dock);
        screen.press(Key::End);
        assert_eq!(screen.press(Key::Enter), Outcome::Launch(0));
        screen.press(Key::Home);
        assert_eq!(screen.press(Key::Enter), Outcome::Launch(2));
        screen.press(Key::Escape);
        assert!(!screen.grid.dock);
    }

    #[test]
    fn holding_the_shortcut_and_failed_writes_do_not_toggle_existing_pins() {
        let mut screen = Screen::new();
        screen.dock(&["Notas"]);
        screen.control(Key::Num3, false);
        assert_eq!(screen.control(Key::D, true), Outcome::Stay);
        assert_eq!(screen.control(Key::D, false), Outcome::Pin(1, false));
        screen.grid.set_pins(&screen.list, None);
        assert!(screen.grid.failed && !screen.grid.saving);
        assert_eq!(screen.press(Key::Enter), Outcome::Launch(1));
        assert_eq!(screen.control(Key::D, false), Outcome::Pin(1, false));
        screen.dock(&[]);
        assert_eq!(screen.press(Key::Enter), Outcome::Stay);
        assert_eq!(screen.control(Key::D, false), Outcome::Stay);
    }

    #[test]
    fn pointer_pin_does_not_launch_and_footer_always_acts_on_the_selection() {
        let mut screen = Screen::new();
        screen.dock(&[]);
        assert_eq!(screen.click(pos2(685., 146.)), Outcome::Pin(1, true));
        screen.dock(&["Notas"]);
        assert_eq!(screen.click(pos2(640., 689.)), Outcome::Pin(0, true));
        screen.dock(&["Notas", "Calculadora"]);
        assert_eq!(screen.click(pos2(640., 185.)), Outcome::Launch(1));
    }

    #[test]
    fn a_held_click_cannot_be_redirected_to_a_replacement_favourite() {
        let mut screen = Screen::new();
        screen.dock(&["Notas"]);
        screen.control(Key::Num3, false);
        screen.frame(vec![]);
        let at = pos2(640., 183.);
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        screen.frame(vec![Event::PointerMoved(at), button(true)]);
        assert_eq!(screen.grid.down, Some(Target::Open(1)));
        screen.dock(&["Calculadora"]);
        assert_eq!(screen.frame(vec![button(false)]), Outcome::Stay);
    }

    #[test]
    fn unchanged_queries_never_rescan_and_browse_has_no_index_vector() {
        let mut cache = Results::default();
        let list = list();
        assert!(cache.update(&list, "", true));
        assert_eq!(cache.matches.capacity(), 0);
        assert!(cache.update(&list, "ter", true));
        assert_eq!(cache.matches, [2]);
        assert!(!cache.update(&list, "ter", true));
        assert!(cache.update(&list, "10/4", true));
        assert_eq!(cache.sum.as_deref(), Some("2,5"));
        assert!(cache.update(&list, "10/4", false));
        assert_eq!(cache.sum.as_deref(), Some("2.5"));
        assert!(cache.update(&list, "", false));
        assert!(cache.sum.is_none() && cache.matches.is_empty());
    }

    #[test]
    fn large_catalogues_paint_only_the_rows_intersecting_the_viewport() {
        let grid = Rect::from_min_size(pos2(0., -120000.), vec2(1024., 150000.));
        let clip = Rect::from_min_size(Pos2::ZERO, vec2(1024., 480.));
        assert_eq!(visible(grid, clip, 8, 10000), 8000..8032);
        assert_eq!(visible(grid, clip.expand(0.5), 8, 10000), 7992..8040);
        assert_eq!(visible(grid, clip, 8, 8002), 8000..8002);
        let mut screen = Screen::new();
        screen.list = (0..1000).flat_map(|_| list()).collect();
        screen.frame(vec![]);
        assert!(screen.grid.icons.len() <= 48);
        assert!(screen.grid.folders.is_empty());
        screen.press(Key::End);
        assert_eq!(screen.press(Key::Enter), Outcome::Launch(2999));
    }

    #[test]
    fn icon_cache_preserves_the_working_set_instead_of_the_entire_catalogue() {
        let mut screen = Screen::new();
        screen.grid.refresh_icons();
        let mut requests = 0;
        for page in 0..50 {
            let mut output = screen.ctx.run_ui(RawInput::default(), |ui| {
                for n in page * 16..page * 16 + 32 {
                    screen.grid.icon(ui, n, &screen.list[0], &mut |_, _| {
                        requests += 1;
                        None
                    });
                }
            });
            output.textures_delta.clear();
            assert!(screen.grid.icons.len() <= 224);
        }
        assert_eq!(requests, 51 * 16);
    }
}
