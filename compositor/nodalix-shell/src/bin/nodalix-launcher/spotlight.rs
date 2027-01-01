// SPDX-License-Identifier: GPL-3.0-or-later
//! Search is local while typing. The web and Lumbre are explicit actions.
//! The dock's application grid shares the catalogue, calculator and icon cache.

mod windows;

use crate::grid::{self, Draw, Grid, Outcome};
use crate::search::{Editor, Filters, Scope};
use egui::{
    Align2, FontId, Key, Modifiers, Rect, Sense, Stroke, Ui, pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};
use nodalia_theme::{Palette, for_egui::color};
use nodalix_shell::{
    apps::{self, Entry},
    signs, theme,
};
use std::{
    collections::{BinaryHeap, HashSet, VecDeque},
    env, fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver, TryRecvError},
    time::Duration,
};

const MAX_FILES: usize = 80;
const FILTER_HEIGHT: f32 = 36.0;

struct File {
    path: PathBuf,
    key: String,
}

/// Keep the best few indices while scanning, with a deterministic path
/// tie-breaker for equal names in different directories.
fn best_files(files: &[File], text: &str, limit: usize) -> Vec<Hit> {
    let query = apps::Query::new(text);
    let mut best = BinaryHeap::with_capacity(limit.min(files.len()));
    for (i, file) in files.iter().enumerate() {
        let Some(rank) = query.rank(&file.key) else {
            continue;
        };
        let item = (rank, &file.key, &file.path, i);
        if best.len() < limit {
            best.push(item);
        } else if let Some(mut worst) = best.peek_mut()
            && item < *worst
        {
            *worst = item;
        }
    }
    best.into_sorted_vec()
        .into_iter()
        .map(|(_, _, _, i)| Hit::File(i))
        .collect()
}

/// Read each folder's exclusion list once, on the index worker. If a list
/// exists but cannot be trusted, do not expose anything in that folder.
fn hidden_names(dir: &Path, remaining: &mut u64) -> Option<String> {
    let path = dir.join(".hidden");
    let meta = match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(String::new()),
        other => other.ok()?,
    };
    let limit = (*remaining).min(1024 * 1024);
    if !meta.is_file() || meta.len() > limit {
        return None;
    }
    let mut list = Vec::new();
    let result = fs::File::open(path)
        .ok()?
        .take(limit + 1)
        .read_to_end(&mut list);
    // Charge partial reads and malformed files to the same per-scan budget.
    *remaining = remaining.saturating_sub(list.len() as u64);
    if result.ok()? as u64 > limit {
        return None;
    }
    String::from_utf8(list).ok()
}

fn index(home: &Path) -> Vec<File> {
    let mut found = Vec::new();
    if !home.is_absolute() || home.parent().is_none() {
        return found;
    }
    let mut todo = VecDeque::from([(home.to_path_buf(), 0)]);
    let mut budget = 12000;
    let mut hidden_budget = 4 * 1024 * 1024;
    while let Some((dir, level)) = todo.pop_front() {
        let Some(list) = hidden_names(&dir, &mut hidden_budget) else {
            continue;
        };
        let hidden: HashSet<_> = list.lines().map(str::trim).collect();
        let Ok(items) = fs::read_dir(dir) else {
            continue;
        };
        for item in items.flatten() {
            if budget == 0 {
                return found;
            }
            budget -= 1;
            let name = item.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.')
                || hidden.contains(name.as_ref())
                || matches!(name.as_ref(), "node_modules" | "target" | "__pycache__")
            {
                continue;
            }
            let Ok(kind) = item.file_type() else { continue };
            if kind.is_file() {
                found.push(File {
                    path: item.path(),
                    key: apps::plain(&name),
                });
            } else if kind.is_dir() && level < 4 {
                todo.push_back((item.path(), level + 1));
            }
        }
    }
    found
}

fn absolute(key: &str) -> Option<PathBuf> {
    env::var_os(key)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

fn reply(stream: &str) -> Option<String> {
    stream.lines().find_map(|line| {
        let e: serde_json::Value = serde_json::from_str(line.strip_prefix("data:")?.trim()).ok()?;
        if e["event"] != "done" {
            return None;
        }
        let answer = &e["answer"];
        if answer["kind"] == "backend_missing" {
            return Some("Lumbre necesita un modelo local. Abre Lumbre para configurarlo.".into());
        }
        answer["text"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.chars().take(12000).collect())
    })
}

fn ask(text: &str) -> Option<String> {
    let dir = absolute("LUMBRE_HOME").or_else(|| {
        let data =
            absolute("XDG_DATA_HOME").or_else(|| Some(absolute("HOME")?.join(".local/share")))?;
        Some(data.join("lumbre"))
    })?;
    let token = fs::read_to_string(dir.join("api-token")).ok()?;
    let token = token.trim();
    if token.is_empty()
        || !token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.+/=".contains(&b))
    {
        return None;
    }
    // No token or question in process listings, no proxy, user curlrc or redirects.
    let mut child = Command::new("/usr/bin/curl")
        .args([
            "--disable",
            "--noproxy",
            "*",
            "--max-time",
            "40",
            "--silent",
            "--fail",
            "--max-filesize",
            "1048576",
            "--config",
            "-",
            "http://127.0.0.1:47110/v1/chat",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let body = serde_json::Value::String(serde_json::json!({"text":text}).to_string());
    let mut input = child.stdin.take()?;
    let sent = writeln!(
        input,
        "header = \"Authorization: Bearer {token}\"\nheader = \"Content-Type: application/json\"\ndata-raw = {body}"
    );
    drop(input);
    let output = child.wait_with_output().ok()?;
    if sent.is_err() || !output.status.success() {
        return None;
    }
    reply(std::str::from_utf8(&output.stdout).ok()?)
}

fn work<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx
}

fn poll<T: Default>(slot: &mut Option<Receiver<T>>, ui: &Ui) -> Option<T> {
    match slot.as_ref()?.try_recv() {
        Err(TryRecvError::Empty) => {
            ui.ctx().request_repaint_after(Duration::from_millis(60));
            None
        }
        result => {
            *slot = None;
            Some(result.unwrap_or_default())
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Hit {
    App(usize),
    Window(u64),
    Multitasking,
    File(usize),
    Sum(String),
    Web,
    Ask,
}
impl Hit {
    fn kind(&self, share: bool) -> &'static str {
        match self {
            Self::App(_) => "Aplicación",
            Self::Window(_) => "Ventana",
            Self::Multitasking => "Ajustes",
            Self::File(_) if share => "Enviar",
            Self::File(_) => "Archivo",
            Self::Sum(_) => "Copiar",
            Self::Web => "Web",
            Self::Ask => "IA local",
        }
    }
}

/// Match a setting locally, with no file scan, service call or network lookup.
fn multitasking_query(text: &str) -> bool {
    const TERMS: &[&str] = &[
        "multitarea",
        "mosaico automatico",
        "gestos",
        "gestos con tres dedos",
        "escritorios",
        "mover ventanas",
        "alt+tab",
        "alt tab",
        "super+t",
        "multitasking",
        "tiling",
        "automatic tiling",
        "gestures",
        "workspaces",
    ];
    let query = apps::plain(text);
    query.len() >= 3 && TERMS.iter().any(|term| term.starts_with(&query))
}

#[derive(Default)]
pub struct Spotlight {
    pub card: Option<(Rect, Rect)>,
    share: bool,
    native: bool,
    editor: Option<Editor>,
    filters: Option<Filters>,
    scope: Scope,
    windows: windows::Index,
    lost_window: bool,
    files: Option<Vec<File>>,
    scanning: Option<Receiver<Vec<File>>>,
    waiting: Option<Receiver<String>>,
    response: Option<String>,
    unavailable: bool,
    selected: usize,
    first: usize,
    navigated: bool,
    wheel: f32,
    hits: Vec<Hit>,
    previous: Option<String>,
}

impl Spotlight {
    pub fn new(share: bool) -> Self {
        Self {
            share,
            native: nodalix_shell::native_session(),
            ..Self::default()
        }
    }
    pub fn send_failed(&mut self) {
        self.response =
            Some("No se pudo abrir el archivo. Comprueba que LocalSend esté activo.".into());
    }
    pub fn open_failed(&mut self) {
        self.unavailable = true;
    }
    pub fn sync_windows(&mut self, windows: &nodalix_shell::windows::Windows, list: &[Entry]) {
        self.windows.update(
            windows.revision(),
            windows.available(),
            windows.visible(),
            list,
        );
    }

    pub fn window_failed(&mut self) {
        self.lost_window = true;
        self.navigated = false;
    }

    fn matches(&self, grid: &Grid, list: &[Entry]) -> Vec<Hit> {
        let q = grid.query.trim();
        if self.share || self.scope == Scope::Files {
            return self
                .files
                .as_ref()
                .map(|files| best_files(files, q, MAX_FILES))
                .unwrap_or_default();
        }
        if self.scope == Scope::Windows {
            return self.windows.matching(q);
        }
        if self.scope == Scope::Apps {
            return apps::matching(list, q).into_iter().map(Hit::App).collect();
        }
        if let Some(question) = q.strip_prefix('?') {
            return if question.trim().is_empty() {
                vec![]
            } else {
                vec![Hit::Ask]
            };
        }
        let mut hits = Vec::new();
        if let Some(value) = grid::answer(q, grid.comma) {
            hits.push(Hit::Sum(value));
        }
        hits.extend(
            apps::matching(list, q)
                .into_iter()
                .take(if q.is_empty() { 5 } else { 3 })
                .map(Hit::App),
        );
        if q.is_empty() {
            return hits;
        }
        if self.native
            && multitasking_query(q)
            && list.iter().any(|app| app.exec == ["nodalix-settings"])
        {
            hits.push(Hit::Multitasking);
        }
        if self.windows.available {
            hits.extend(self.windows.matching(q).into_iter().take(3));
        }
        if let Some(files) = &self.files {
            hits.extend(best_files(files, q, 3));
        }
        if grid.web {
            hits.push(Hit::Web);
        }
        hits.push(Hit::Ask);
        hits
    }

    fn choose(&mut self, grid: &Grid, hit: &Hit) -> Outcome {
        let text = grid.query.trim();
        match hit {
            Hit::App(i) => Outcome::Launch(*i),
            Hit::Window(token) => Outcome::Activate(*token),
            Hit::Multitasking => Outcome::Multitasking,
            Hit::File(i) => {
                let file = self.files.as_ref().unwrap()[*i].path.clone();
                if self.share {
                    Outcome::Send(file)
                } else {
                    Outcome::Open(file)
                }
            }
            Hit::Sum(s) => Outcome::Copy(s.clone()),
            Hit::Web => Outcome::Search(text.to_owned()),
            Hit::Ask => {
                let question = text.trim_start_matches('?').trim().to_owned();
                if self.waiting.is_none() && !question.is_empty() {
                    self.waiting = Some(work(move || {
                        ask(&question).unwrap_or_else(||"Lumbre no está disponible. Inicia el servicio local e inténtalo de nuevo.".into())
                    }));
                }
                Outcome::Stay
            }
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        p: &Palette,
        grid: &mut Grid,
        list: &[Entry],
        draw: &mut Draw<'_>,
    ) -> Outcome {
        let whole = ui.max_rect();
        let outside = ui.interact(whole, ui.scope_id().with("outside"), Sense::click());
        let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        if pressed(Key::Escape) {
            return Outcome::Close;
        }
        let reveal = ui.input_mut(|input| input.consume_key(Modifiers::SHIFT, Key::Enter));
        let web = ui.input_mut(|input| input.consume_key(Modifiers::CTRL, Key::Enter));
        let (up, down, enter) = (
            pressed(Key::ArrowUp),
            pressed(Key::ArrowDown),
            pressed(Key::Enter),
        );
        let results = self.waiting.is_none() && self.response.is_none();
        let page_up = results && pressed(Key::PageUp);
        let page_down = results && pressed(Key::PageDown);
        let width = (whole.width() - 24.0).clamp(100.0, 606.0);
        let x = whole.center().x - width * 0.5;
        let y = whole.top()
            + ((whole.height() - 486.0) * 0.46).clamp(8.0, whole.height().max(40.0) * 0.23);
        let background = ui.painter().add(egui::Shape::Noop);
        let previous_scope = self.scope;
        let mut top = y + 65.0;
        if !self.share {
            // Never drop a local search into All on a disconnect.
            let windows = self.windows.available || self.scope == Scope::Windows;
            let area = Rect::from_min_size(
                pos2(x + 14.0, top - 7.0),
                vec2(
                    (width - 28.0).min(if windows { 420.0 } else { 342.0 }),
                    30.0,
                ),
            );
            let compact = windows && area.width() < 366.0;
            if self
                .filters
                .as_ref()
                .is_none_or(|f| !f.fits(windows, compact))
            {
                self.filters = Some(Filters::new(p, windows, compact, self.scope));
            }
            if let Some(filters) = &mut self.filters {
                self.scope = filters.show(ui, area, p);
            }
            top += FILTER_HEIGHT;
        }
        let switched = self.scope != previous_scope;
        let hint = match (self.share, self.scope) {
            (true, _) => "Enviar con LocalSend",
            (_, Scope::All) => "Buscar o preguntar a Lumbre",
            (_, Scope::Apps) => "Buscar aplicaciones",
            (_, Scope::Files) => "Buscar archivos",
            (_, Scope::Windows) => "Buscar ventanas abiertas",
        };
        let clear = Rect::from_center_size(pos2(x + width - 32.0, y + 32.0), vec2(30., 30.));
        if !grid.query.is_empty() {
            let button = ui.interact(clear, ui.scope_id().with("clear-query"), Sense::click());
            if button.hovered() {
                ui.painter()
                    .circle_filled(clear.center(), 12., color(p.control_bg_hover));
            }
            for d in [vec2(4.5, 4.5), vec2(-4.5, 4.5)] {
                ui.painter().line_segment(
                    [clear.center() - d, clear.center() + d],
                    Stroke::new(1.7, color(p.text_secondary)),
                );
            }
            if button.on_hover_text("Borrar búsqueda").clicked() {
                grid.query.clear();
            }
        }
        let search = Rect::from_min_size(
            pos2(x + 52.0, y + 14.0),
            vec2((width - 104.0).max(1.0), 36.0),
        );
        let editor = self
            .editor
            .get_or_insert_with(|| Editor::new(&grid.query, hint, 20.0));
        editor.show(ui, search, p, &mut grid.query, hint);
        let lens = pos2(x + 28.0, y + 31.0);
        let stroke = Stroke::new(1.9, color(p.text_secondary));
        ui.painter().circle_stroke(lens, 7.5, stroke);
        ui.painter()
            .line_segment([lens + vec2(5.5, 5.5), lens + vec2(11.0, 11.0)], stroke);

        if web
            && !switched
            && self.scope == Scope::All
            && grid.web
            && !self.share
            && !grid.query.trim().is_empty()
            && !grid.query.trim().starts_with('?')
        {
            return Outcome::Search(grid.query.trim().to_owned());
        }
        let changed = switched || self.previous.as_ref() != Some(&grid.query);
        if changed {
            self.lost_window = false;
            self.unavailable = false;
            self.previous = Some(grid.query.clone());
            self.selected = 0;
            self.first = 0;
            self.navigated = false;
            self.wheel = 0.0;
            self.waiting = None;
            self.response = None;
        }
        if self.files.is_none()
            && self.scanning.is_none()
            && (self.share
                || self.scope == Scope::Files
                || (self.scope == Scope::All
                    && !grid.query.trim().is_empty()
                    && !grid.query.trim().starts_with('?')))
        {
            self.scanning = Some(work(|| {
                absolute("HOME")
                    .map(|home| index(&home))
                    .unwrap_or_default()
            }));
        }
        let found = poll(&mut self.scanning, ui);
        let windows_changed = std::mem::take(&mut self.windows.changed);
        let arrived = (found.is_some() && matches!(self.scope, Scope::All | Scope::Files))
            || (windows_changed
                && !self.share
                && (self.scope == Scope::Windows
                    || (self.scope == Scope::All
                        && !grid.query.trim().is_empty()
                        && !grid.query.trim().starts_with('?'))));
        if found.is_some() {
            self.files = found;
        }
        let selection = if arrived {
            self.hits.get(self.selected).cloned()
        } else {
            None
        };
        if changed || arrived {
            self.hits = self.matches(grid, list);
            if !changed
                && let Some(previous) = selection.as_ref()
                && (self.navigated || matches!(previous, Hit::Window(_)))
            {
                if let Some(i) = self.hits.iter().position(|hit| hit == previous) {
                    self.selected = i;
                } else {
                    self.selected = self.selected.min(self.hits.len().saturating_sub(1));
                    if matches!(previous, Hit::Window(_)) {
                        self.window_failed();
                    }
                }
            }
        }
        if let Some(text) = poll(&mut self.waiting, ui) {
            self.response = Some(text);
        }
        ui.painter().hline(
            x + 18.0..=x + width - 18.0,
            top,
            Stroke::new(1.0, color(p.border_subtle)),
        );
        top += 8.0;
        let rows = (((whole.bottom() - top - 66.0) / 46.0).floor() as usize).clamp(1, 8);
        let n = self.hits.len();
        if self.scope == Scope::Windows && width >= 580.0 && self.windows.available {
            let count = if n == 1 {
                "1 ventana".to_owned()
            } else {
                format!("{n} ventanas")
            };
            ui.painter().text(
                pos2(x + width - 23.0, y + 73.0),
                Align2::RIGHT_CENTER,
                count,
                FontId::proportional(12.0),
                color(p.text_secondary),
            );
        }
        let mut action = Outcome::Stay;
        if self.response.is_some() || self.waiting.is_some() || n == 0 {
            let text = self
                .response
                .as_deref()
                .unwrap_or(if self.waiting.is_some() {
                    "Consultando a Lumbre…"
                } else if self.scope == Scope::Apps {
                    "No hay aplicaciones que coincidan."
                } else if self.scope == Scope::Windows {
                    if !self.windows.available {
                        "La lista de ventanas ya no está disponible."
                    } else if grid.query.trim().is_empty() {
                        "No hay ventanas abiertas."
                    } else {
                        "No hay ventanas que coincidan."
                    }
                } else if self.scanning.is_some() {
                    "Buscando archivos…"
                } else if self.share || self.scope == Scope::Files {
                    "No hay archivos que coincidan."
                } else if grid.query.trim().is_empty() {
                    "Escribe para buscar aplicaciones o archivos."
                } else {
                    "Escribe tu pregunta después de ?"
                });
            let bounds = Rect::from_min_size(
                pos2(x + 22.0, top + 8.0),
                vec2(width - 44.0, rows as f32 * 46.0),
            );
            let size = ui
                .scope_builder(egui::UiBuilder::new().max_rect(bounds), |ui| {
                    egui::ScrollArea::vertical()
                        .max_height(bounds.height())
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(text)
                                    .size(15.0)
                                    .color(color(p.text_primary)),
                            );
                        })
                        .inner_rect
                        .height()
                })
                .inner;
            top += size + 22.0;
            if enter
                && let Some(answer) = &self.response
                && !self.share
            {
                return Outcome::Copy(answer.clone());
            }
        } else {
            let original = self.selected;
            if up {
                self.selected = (self.selected + n - 1) % n;
            }
            if down {
                self.selected = (self.selected + 1) % n;
            }
            let before_page = self.selected;
            if page_up {
                self.selected = self.selected.saturating_sub(rows);
            }
            if page_down {
                self.selected = self.selected.saturating_add(rows).min(n - 1);
            }
            if self.selected != before_page {
                self.navigated = true;
                // Keep the cursor on the same row when a full page is available.
                let offset = before_page.saturating_sub(self.first).min(rows - 1);
                self.first = self.selected.saturating_sub(offset);
            }
            self.wheel += ui.input(|i| i.smooth_scroll_delta.y);
            let steps = (self.wheel / 32.0).trunc() as isize;
            self.wheel -= steps as f32 * 32.0;
            self.selected = self.selected.saturating_add_signed(-steps).min(n - 1);
            self.navigated |= up || down || steps != 0;
            if up || down || page_up || page_down || steps != 0 {
                self.lost_window = false;
            }
            // Returning to a preceding row must not move the whole list under the pointer.
            self.first = self
                .first
                .min(n.saturating_sub(rows))
                .clamp(self.selected.saturating_sub(rows - 1), self.selected);
            let start = self.first;
            let mut chosen = None;
            // A late file scan can move Web or Ask under a held pointer. Only
            // finish a click on the same query, result and on-screen slot.
            let results_id = ui.scope_id().with(("results", self.scope, &grid.query));
            for (i, hit) in self.hits.iter().enumerate().skip(start).take(rows) {
                let row = Rect::from_min_size(pos2(x + 9.0, top), vec2(width - 18.0, 44.0));
                let button = ui.interact(row, results_id.with((i - start, hit)), Sense::click());
                if button.hovered() && ui.input(|input| input.pointer.delta() != egui::Vec2::ZERO) {
                    self.selected = i;
                    self.lost_window = false;
                }
                if !self.share
                    && let Hit::File(k) = hit
                    && button.secondary_clicked()
                    && button
                        .interact_pointer_pos()
                        .is_some_and(|at| row.contains(at))
                {
                    action = Outcome::Reveal(self.files.as_ref().unwrap()[*k].path.clone());
                }
                if button.clicked()
                    && button
                        .interact_pointer_pos()
                        .is_none_or(|at| row.contains(at))
                {
                    chosen = Some(hit.clone());
                }
                // Keep animation state bounded by the visible rows while typing.
                let highlight = ui.scope_id().with(("highlight", i - start));
                let amount = theme::emphasis(ui.ctx(), highlight, self.selected == i);
                ui.painter()
                    .rect_filled(row, 11.0, color(p.accent_subtle).gamma_multiply(amount));
                let point = row.left_center() + vec2(23.0, 0.0);
                let mut glyph = Some(signs::DOCUMENT);
                let mut kind = hit.kind(self.share);
                let mut sub = None;
                let title = match hit {
                    Hit::App(k) => {
                        let item = &list[*k];
                        if self.scope == Scope::Apps {
                            kind = item.folder;
                        }
                        if let Some(icon) = grid.icon(ui, *k, item, draw) {
                            egui::Image::new(icon)
                                .paint_at(ui, Rect::from_center_size(point, vec2(28.0, 28.0)));
                            glyph = None;
                        }
                        item.name.clone()
                    }
                    Hit::Window(token) => {
                        let Some(window) = self.windows.get(*token) else {
                            continue;
                        };
                        kind = if window.minimized {
                            "Minimizada"
                        } else if window.active {
                            "Activa"
                        } else if self.scope == Scope::Windows {
                            ""
                        } else {
                            kind
                        };
                        glyph = None;
                        if let Some(k) = window.app
                            && let Some(icon) = grid.icon(ui, k, &list[k], draw)
                        {
                            egui::Image::new(icon)
                                .paint_at(ui, Rect::from_center_size(point, vec2(28.0, 28.0)));
                        } else {
                            let rect = Rect::from_center_size(point, vec2(20.0, 16.0));
                            let stroke = Stroke::new(1.6, color(p.accent_default));
                            ui.painter()
                                .rect_stroke(rect, 3.5, stroke, egui::StrokeKind::Inside);
                            ui.painter().hline(rect.x_range(), rect.top() + 5.0, stroke);
                        }
                        sub = window.subtitle.clone();
                        window.title.clone()
                    }
                    Hit::Multitasking => {
                        glyph = Some(signs::SETTINGS);
                        sub = Some("Mosaico, escritorios y gestos".to_owned());
                        "Multitarea".to_owned()
                    }
                    Hit::File(k) => {
                        let path = &self.files.as_ref().unwrap()[*k].path;
                        let (description, symbol) = signs::file_kind(path);
                        glyph = Some(symbol);
                        if !self.share {
                            kind = description;
                        }
                        sub = path.parent().map(|dir| {
                            let home = absolute("HOME");
                            let short = home
                                .as_deref()
                                .and_then(|root| dir.strip_prefix(root).ok())
                                .unwrap_or(dir);
                            if short.as_os_str().is_empty() {
                                "Carpeta personal".into()
                            } else {
                                short.display().to_string()
                            }
                        });
                        path.file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned()
                    }
                    Hit::Sum(value) => {
                        glyph = None;
                        ui.painter().text(
                            point,
                            Align2::CENTER_CENTER,
                            "=",
                            FontId::proportional(19.0),
                            color(p.accent_default),
                        );
                        value.clone()
                    }
                    Hit::Web => {
                        glyph = Some(signs::SEARCH);
                        format!("Buscar «{}» en la web", grid.query.trim())
                    }
                    Hit::Ask => {
                        glyph = Some(signs::CHAT);
                        "Preguntar a Lumbre".to_owned()
                    }
                };
                if let Some(icon) = glyph {
                    icon.paint(
                        ui,
                        Rect::from_center_size(point, vec2(18.0, 18.0)),
                        p.accent_default,
                    );
                }
                // Give narrow screens the whole file name line. Its directory
                // already distinguishes a document from an application.
                let right = if kind.is_empty()
                    || (width < 380.0 && !self.share && matches!(hit, Hit::File(_)))
                {
                    row.right() - 14.0
                } else {
                    ui.painter()
                        .text(
                            row.right_center() - vec2(14.0, 0.0),
                            Align2::RIGHT_CENTER,
                            kind,
                            FontId::proportional(12.0),
                            color(p.text_secondary),
                        )
                        .left()
                        - 12.0
                };
                let label = |text, size, ink, dy| {
                    let mut job =
                        LayoutJob::simple_singleline(text, FontId::proportional(size), color(ink));
                    job.wrap = TextWrapping::truncate_at_width((right - point.x - 24.0).max(1.0));
                    let line = ui.painter().layout_job(job);
                    ui.painter().galley(
                        point + vec2(24.0, dy - line.size().y * 0.5),
                        line,
                        color(ink),
                    );
                };
                label(
                    title,
                    15.0,
                    p.text_primary,
                    if sub.is_some() { -8.0 } else { 0.0 },
                );
                if let Some(parent) = sub {
                    label(parent, 11.0, p.text_secondary, 9.0);
                }
                top += 46.0;
            }
            if self.selected != original {
                self.unavailable = false;
            }
            // An answer to Enter must belong to the result the user saw.
            if reveal
                && !self.lost_window
                && !self.share
                && !changed
                && !arrived
                && self.selected == original
                && let Some(Hit::File(i)) = self.hits.get(self.selected)
            {
                action = Outcome::Reveal(self.files.as_ref().unwrap()[*i].path.clone());
            }
            if enter
                && !self.lost_window
                && !switched
                && let Some(hit) = self.hits.get(self.selected)
                && (!arrived || selection.as_ref() == Some(hit))
            {
                // A failed file lookup must never silently become a network request.
                let explicit = self.navigated || grid.query.trim().starts_with('?');
                if explicit || !matches!(hit, Hit::Web | Hit::Ask) {
                    chosen = Some(hit.clone());
                }
            }
            if matches!(action, Outcome::Reveal(_)) {
                ui.ctx().request_repaint();
            } else if let Some(hit) = chosen {
                action = self.choose(grid, &hit);
                ui.ctx().request_repaint();
            }
        }
        let position = (self.response.is_none() && self.waiting.is_none() && n > rows)
            .then(|| format!("{} / {n}", self.selected + 1));
        let compact = width < if position.is_some() { 450.0 } else { 390.0 };
        let footer = if self.lost_window {
            if compact {
                "Ventana no disponible"
            } else {
                "Ventana no disponible   ·   Elige otro resultado"
            }
        } else if self.unavailable {
            "No se pudo abrir el archivo"
        } else if !self.share
            && self.response.is_none()
            && grid.web
            && !self.navigated
            && self.hits.first() == Some(&Hit::Web)
        {
            if compact {
                "Ctrl + Intro para buscar en la web"
            } else {
                "Ctrl + Intro para buscar en la web   ·   ? para preguntar a Lumbre"
            }
        } else if self.share {
            if n == MAX_FILES {
                "LocalSend   ·   Hasta 80 resultados"
            } else if compact {
                "LocalSend"
            } else {
                "LocalSend   ·   Elige el dispositivo en el siguiente paso"
            }
        } else if self.response.is_none()
            && self.waiting.is_none()
            && matches!(self.hits.get(self.selected), Some(Hit::File(_)))
        {
            if compact {
                "Mayús + Intro para ver en carpeta"
            } else {
                "Intro para abrir   ·   Mayús + Intro para mostrar en Archivador"
            }
        } else if self.response.is_none()
            && self.waiting.is_none()
            && matches!(self.hits.get(self.selected), Some(Hit::Window(_)))
        {
            if compact {
                "Intro para ir a la ventana"
            } else if self.scope == Scope::Windows {
                "Intro para ir a la ventana   ·   Ctrl + 1 para volver a Todo"
            } else {
                "Intro para ir a la ventana   ·   Ctrl + 4 para ver todas"
            }
        } else if self.scope != Scope::All {
            if compact {
                "Ctrl + 1 para volver a Todo"
            } else if self.scope == Scope::Files && n == MAX_FILES {
                "Hasta 80 archivos   ·   Escribe para acotar la búsqueda"
            } else if n == 0 {
                "Ctrl + 1 para volver a Todo"
            } else {
                "Intro para abrir   ·   Ctrl + 1 para volver a Todo"
            }
        } else if self.response.is_some() {
            "Intro para copiar   ·   Esc para cerrar"
        } else if compact {
            "? para preguntar a Lumbre"
        } else if self.windows.available {
            "Ctrl + 4 para ver ventanas   ·   ? para preguntar a Lumbre"
        } else {
            "Aplicaciones y archivos   ·   ? para preguntar a Lumbre"
        };
        let bottom = top + 35.0;
        let card = Rect::from_min_max(pos2(x, y), pos2(x + width, bottom));
        self.card = Some((card, whole));
        ui.painter().set(background, theme::card(ui.ctx(), card, p));
        let painter = ui.painter().with_clip_rect(card.shrink(8.0));
        let ink = color(p.text_secondary);
        let font = FontId::proportional(12.0);
        let mut available = width - 44.0;
        if let Some(position) = position {
            let rect = painter.text(
                pos2(card.right() - 22.0, top + 14.0),
                Align2::RIGHT_CENTER,
                position,
                font.clone(),
                ink,
            );
            available -= rect.width() + 14.0;
        }
        let mut job = LayoutJob::simple_singleline(footer.into(), font, ink);
        job.wrap = TextWrapping::truncate_at_width(available.max(1.0));
        let line = painter.layout_job(job);
        painter.galley(pos2(x + 22.0, top + 14.0 - line.size().y * 0.5), line, ink);
        if outside.clicked()
            && outside
                .interact_pointer_pos()
                .is_some_and(|at| !card.contains(at))
        {
            return Outcome::Close;
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, RawInput};
    use nodalia_theme::{Accent, Mode};

    fn file(name: &str) -> File {
        let path = PathBuf::from(name);
        let key = apps::plain(path.file_name().unwrap().to_str().unwrap());
        File { path, key }
    }

    #[test]
    fn file_search_prioritizes_phrases_and_breaks_ties_by_path() {
        let files = [
            file("/z/Ángulo ataque.pdf"),
            file("/a/Ángulo ataque.pdf"),
            file("/b/ataque tabla de ángulos.ods"),
            file("/b/mi angulo ataque.txt"),
            file("/c/ataque.pdf"),
        ];
        assert_eq!(
            best_files(&files, "angulo ataque", 3),
            [Hit::File(1), Hit::File(0), Hit::File(3)]
        );
        assert_eq!(
            best_files(&files, "angulo ataque", 80).last(),
            Some(&Hit::File(2))
        );
        assert!(best_files(&files, "", 0).is_empty());
    }

    #[test]
    fn bounded_results_match_a_complete_sort_at_the_file_budget() {
        let files: Vec<_> = (0..12_000)
            .rev()
            .map(|n| file(&format!("/grupo-{n}/datos {}.ods", n % 137)))
            .collect();
        for text in ["", "datos", "8 datos", "inexistente"] {
            let query = apps::Query::new(text);
            let mut found: Vec<_> = files
                .iter()
                .enumerate()
                .filter_map(|(i, f)| Some((query.rank(&f.key)?, &f.key, &f.path, i)))
                .collect();
            found.sort_unstable();
            for limit in [3, 80] {
                let expected: Vec<_> = found
                    .iter()
                    .take(limit)
                    .map(|item| Hit::File(item.3))
                    .collect();
                assert_eq!(best_files(&files, text, limit), expected);
            }
        }
    }

    #[test]
    fn browse_files_without_following_symlinks_or_private_folders() {
        let home = env::temp_dir().join(format!("nodalix-find-{}", std::process::id()));
        fs::create_dir(&home).unwrap();
        for folder in ["Documentos", ".privado", "target"] {
            fs::create_dir(home.join(folder)).unwrap();
            fs::write(home.join(folder).join("Avión.pdf"), b"").unwrap();
        }
        std::os::unix::fs::symlink(&home, home.join("cycle")).unwrap();
        let files = index(&home);
        fs::remove_dir_all(&home).unwrap();
        assert_eq!(files.len(), 1);
        let mut view = Spotlight {
            files: Some(files),
            ..Default::default()
        };
        let mut grid = Grid::new(true, true);
        grid.query = "avion".into();
        assert_eq!(view.matches(&grid, &[]), [Hit::File(0), Hit::Web, Hit::Ask]);
        let file = home.join("Documentos/Avión.pdf");
        assert_eq!(
            view.choose(&grid, &Hit::File(0)),
            Outcome::Open(file.clone())
        );
        view.share = true;
        assert_eq!(view.matches(&grid, &[]), [Hit::File(0)]);
        assert_eq!(view.choose(&grid, &Hit::File(0)), Outcome::Send(file));
    }
    #[test]
    fn native_multitasking_is_an_explicit_local_destination_only_in_all_results() {
        let list = [apps::parse(
            "[Desktop Entry]\nType=Application\nName=Ajustes\nExec=nodalix-settings",
            "es",
        )
        .unwrap()];
        let mut view = Spotlight {
            native: true,
            ..Default::default()
        };
        let mut grid = Grid::new(true, true);
        for term in [
            "Mosaico automático",
            "multitarea",
            "gestos",
            "Alt+Tab",
            "tiling",
        ] {
            grid.query = term.into();
            assert_eq!(view.matches(&grid, &list).first(), Some(&Hit::Multitasking));
            assert_eq!(
                view.choose(&grid, &Hit::Multitasking),
                Outcome::Multitasking
            );
        }
        for term in ["", "mo", "mosaico.pdf", "? gestos", "mosaico; otro"] {
            grid.query = term.into();
            assert!(!view.matches(&grid, &list).contains(&Hit::Multitasking));
        }
        grid.query = "gestos".into();
        assert!(!view.matches(&grid, &[]).contains(&Hit::Multitasking));
        for scope in [Scope::Apps, Scope::Files] {
            view.scope = scope;
            assert!(!view.matches(&grid, &list).contains(&Hit::Multitasking));
        }
        view.scope = Scope::All;
        view.share = true;
        assert!(!view.matches(&grid, &list).contains(&Hit::Multitasking));
        view.share = false;
        view.native = false;
        assert!(!view.matches(&grid, &list).contains(&Hit::Multitasking));
    }

    #[test]
    fn reads_only_a_final_answer_and_handles_a_missing_backend() {
        assert_eq!(reply(r#"data: {"event":"routed","text":"private"}"#), None);
        assert_eq!(
            reply("data: wrong\n\ndata: {\"event\":\"done\",\"answer\":{\"text\":\"Hola\"}}\n")
                .as_deref(),
            Some("Hola")
        );
        assert!(
            reply(r#"data: {"event":"done","answer":{"kind":"backend_missing"}}"#)
                .unwrap()
                .contains("modelo local")
        );
    }
    #[test]
    fn questions_and_web_search_are_explicit_and_never_part_of_send() {
        let mut grid = Grid::new(true, false);
        grid.query = "una cosa".into();
        let view = Spotlight::default();
        assert_eq!(view.matches(&grid, &[]), [Hit::Ask]);
        grid.web = true;
        grid.query = "? una cosa".into();
        assert_eq!(view.matches(&grid, &[]), [Hit::Ask]);
        assert!(Spotlight::new(true).matches(&grid, &[]).is_empty());
        grid.query = "5+6".into();
        assert_eq!(view.matches(&grid, &[])[0], Hit::Sum("11".into()));
    }
    #[test]
    fn paging_keeps_the_highlight_visible_and_reversing_keeps_the_viewport_still() {
        let ctx = egui::Context::default();
        let palette = Mode::Dark.palette_with(Accent::Nodalix);
        let mut view = Spotlight::new(true);
        view.files = Some(
            (0..40)
                .map(|i| file(&format!("/d/archivo-{i:02}")))
                .collect(),
        );
        let mut grid = Grid::new(true, true);
        let mut frame = |view: &mut Spotlight, key: Option<Key>| {
            let mut action = Outcome::Stay;
            let events = key
                .into_iter()
                .map(|key| Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                })
                .collect();
            let input = RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(640., 480.))),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                action = view.show(ui, &palette, &mut grid, &[], &mut |_, _| None);
            });
            output.textures_delta.clear();
            action
        };
        frame(&mut view, None);
        frame(&mut view, Some(Key::PageDown));
        let next = view.selected;
        assert!(next > 1);
        assert_eq!(view.first, next);
        let top = view.first;
        frame(&mut view, Some(Key::ArrowDown));
        assert_eq!((view.selected, view.first), (next + 1, top));
        frame(&mut view, Some(Key::ArrowUp));
        assert_eq!((view.selected, view.first), (next, top));
        frame(&mut view, Some(Key::ArrowUp));
        assert_eq!((view.selected, view.first), (next - 1, top - 1));
        frame(&mut view, Some(Key::PageUp));
        assert_eq!((view.selected, view.first), (0, 0));
        for _ in 0..10 {
            frame(&mut view, Some(Key::PageDown));
        }
        assert_eq!(
            frame(&mut view, Some(Key::Enter)),
            Outcome::Send(PathBuf::from("/d/archivo-39"))
        );
    }

    #[test]
    fn paging_a_short_screen_shows_the_position_without_covering_the_hint() {
        let ctx = egui::Context::default();
        let palette = Mode::Light.palette_with(Accent::Nodalix);
        let mut view = Spotlight::new(true);
        view.files = Some(
            (0..110)
                .map(|i| file(&format!("/d/archivo-{i:03}")))
                .collect(),
        );
        let mut grid = Grid::new(true, true);
        for (width, height) in [(320., 240.), (450., 310.), (800., 480.)] {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, height))),
                events: vec![Event::Key {
                    key: Key::PageDown,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                view.show(ui, &palette, &mut grid, &[], &mut |_, _| None);
            });
            output.textures_delta.clear();
            let (card, screen) = view.card.unwrap();
            assert!(screen.contains_rect(card));
            let counter = format!("{} / 80", view.selected + 1);
            let mut hint_right = None;
            let mut count_left = None;
            for shape in output.shapes {
                if let egui::Shape::Text(text) = shape.shape {
                    if text.galley.text() == counter {
                        count_left = Some(text.pos.x);
                    } else if text.galley.text().starts_with("LocalSend") {
                        hint_right = Some(text.pos.x + text.galley.size().x);
                    }
                }
            }
            assert!(hint_right.unwrap() < count_left.unwrap());
        }
    }

    #[test]
    fn late_files_and_edits_do_not_redirect_a_held_click() {
        for (arrive, edit, expected) in [
            (1, false, Outcome::Open(PathBuf::from("/d/Ángulo.pdf"))),
            (2, false, Outcome::Stay),
            (3, false, Outcome::Stay),
            (4, false, Outcome::Stay),
            (5, false, Outcome::Search("angulo".into())),
            (5, true, Outcome::Stay),
        ] {
            let ctx = egui::Context::default();
            let palette = Mode::Light.palette_with(Accent::Nodalix);
            let mut grid = Grid::new(true, true);
            grid.query = "angulo".into();
            let (send, receive) = mpsc::channel();
            let mut view = Spotlight {
                scanning: Some(receive),
                ..Default::default()
            };
            for frame in 0..=5 {
                if frame == arrive {
                    send.send(vec![file("/d/Ángulo.pdf")]).unwrap();
                }
                if edit && frame == 3 {
                    grid.query = "perfil".into();
                }
                let mut events = Vec::new();
                if let Some((card, _)) = view.card {
                    let pos = card.min + vec2(92., 92. + FILTER_HEIGHT);
                    if frame == 1 {
                        events.push(Event::PointerMoved(pos));
                    } else if frame == 2 || frame == 4 {
                        events.push(Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: frame == 2,
                            modifiers: Modifiers::NONE,
                        });
                    }
                }
                let mut action = Outcome::Stay;
                let input = RawInput {
                    events,
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(640., 480.))),
                    ..Default::default()
                };
                let mut output = ctx.run_ui(input, |ui| {
                    action = view.show(ui, &palette, &mut grid, &[], &mut |_, _| None);
                });
                output.textures_delta.clear();
                assert!(view.waiting.is_none());
                if frame == 4 {
                    assert_eq!(action, expected, "arrival {arrive}, edit {edit}");
                } else {
                    assert_eq!(action, Outcome::Stay);
                }
            }
        }
    }

    #[test]
    fn typing_enter_escape_and_privacy_with_a_real_text_field() {
        let ctx = egui::Context::default();
        let palette = Mode::Dark.palette_with(Accent::Nodalix);
        let apps = [apps::parse(
            "[Desktop Entry]\nType=Application\nName=Terminal\nExec=term",
            "es",
        )
        .unwrap()];
        let mut view = Spotlight {
            files: Some(vec![]),
            ..Default::default()
        };
        let mut grid = Grid::new(true, true);
        let mut frame = |events| {
            let mut action = Outcome::Stay;
            let mut output = ctx.run_ui(
                RawInput {
                    events,
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(800., 480.))),
                    ..Default::default()
                },
                |ui| {
                    action = view.show(ui, &palette, &mut grid, &apps, &mut |_, _| None);
                },
            );
            output.textures_delta.clear();
            assert!(view.card.unwrap().1.contains_rect(view.card.unwrap().0));
            action
        };
        let key = |key, modifiers| {
            vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }]
        };
        frame(vec![]);
        frame(vec![Event::Text("term".into())]);
        assert_eq!(frame(key(Key::Enter, Modifiers::NONE)), Outcome::Launch(0));
        frame(vec![Event::Text("zzz".into())]);
        assert_eq!(frame(key(Key::Enter, Modifiers::NONE)), Outcome::Stay);
        assert_eq!(
            frame(key(Key::Enter, Modifiers::CTRL)),
            Outcome::Search("termzzz".into())
        );
        assert_eq!(frame(key(Key::Escape, Modifiers::NONE)), Outcome::Close);
    }
}

#[cfg(test)]
mod filters;
