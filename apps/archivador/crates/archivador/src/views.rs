// SPDX-License-Identifier: GPL-3.0-or-later
//! A pane's files on screen, as a list, a grid or columns. Only what is in sight is drawn, so a
//! folder with thousands of files costs what the window shows. The views say what was done to
//! them in [`Ev`]; the window carries it out.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use archivador_core::entry::{Entry, SortKey};
use archivador_core::format;
use archivador_core::settings::View;
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, Id, Key, Modifiers, Pos2, Rect, Response, Sense,
    Stroke, StrokeKind, TextureHandle, Ui, UiBuilder,
};
use nodalix_nui::theme::{row_fill, Look};
use nodalix_nui::widgets;

use crate::actions::Act;
use crate::i18n::tr;
use crate::icons::Icons;
use crate::pane::Pane;
use crate::system;
use crate::thumbs::{self, Thumbs};

/// What was done to the files of a pane.
#[derive(Debug, Clone, PartialEq)]
pub enum Ev {
    /// A file or folder was opened.
    Open(PathBuf),
    /// A folder was asked for in a new tab.
    OpenInTab(PathBuf),
    /// Go to this folder.
    Go(PathBuf),
    /// A menu was asked for, on the selected files (`true`) or on the empty part.
    Menu(Pos2, bool),
    /// The selection is dragged.
    Drag,
    Sort(SortKey),
    /// An action from a button of the views.
    Act(Act),
}

/// A place on screen that files can be dropped on.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub rect: Rect,
    pub into: PathBuf,
}

/// What the views need from the window.
pub struct Ctx<'a> {
    pub look: &'a Look,
    pub icons: &'a mut Icons,
    pub thumbs: &'a mut Thumbs,
    /// Whether many files can be chosen.
    pub multiple: bool,
    /// Whether the keys are the files': not while typing, nor with a menu or a card open.
    pub keyboard: bool,
    /// What is being dragged, if anything.
    pub dragging: &'a [PathBuf],
    pub events: Vec<Ev>,
    pub targets: Vec<Target>,
}

/// The shape of the list, the grid and the columns.
const ROW: f32 = 40.0;
const TILE: egui::Vec2 = vec2(128.0, 156.0);
const COLUMN_ROW: f32 = 30.0;
const COLUMN: f32 = 250.0;
const PREVIEW: f32 = 280.0;
const MODIFIED: f32 = 150.0;
const SIZE: f32 = 90.0;

/// The rubber band, in the list's own coordinates.
#[derive(Debug, Clone)]
struct Band {
    from: Pos2,
    base: HashSet<PathBuf>,
}

/// Where each item of a view sits, relative to the top left of its content.
#[derive(Debug, Clone, Copy)]
struct Layout {
    columns: usize,
    cell: egui::Vec2,
}

impl Layout {
    fn rect(&self, at: usize) -> Rect {
        let (row, column) = (at / self.columns, at % self.columns);
        Rect::from_min_size(
            pos2(column as f32 * self.cell.x, row as f32 * self.cell.y),
            self.cell,
        )
    }

    fn rows(&self, items: usize) -> usize {
        items.div_ceil(self.columns)
    }

    /// The items the rectangle touches.
    fn inside(&self, area: Rect, items: usize) -> Vec<usize> {
        let first = (area.top() / self.cell.y).floor().max(0.0) as usize;
        let last = (area.bottom() / self.cell.y).floor().max(0.0) as usize;
        (first * self.columns..((last + 1) * self.columns).min(items))
            .filter(|&at| self.rect(at).shrink(4.0).intersects(area))
            .collect()
    }
}

/// The text in one line, cut with an ellipsis at `width`.
pub fn line(
    ui: &Ui,
    at: Pos2,
    anchor: Align2,
    text: &str,
    font: egui::FontId,
    ink: Color32,
    width: f32,
) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(8.0));
    let galley = ui.painter().layout_job(job);
    let at = anchor.anchor_size(at, galley.size());
    ui.painter().galley(at.min, galley, ink);
}

/// Draws `texture` fitted inside `rect`, keeping its shape.
pub fn picture(ui: &Ui, texture: &TextureHandle, rect: Rect, ghost: bool) {
    let size = texture.size_vec2();
    let scale = (rect.width() / size.x).min(rect.height() / size.y);
    let fitted = Rect::from_center_size(rect.center(), size * scale);
    let tint = if ghost {
        Color32::WHITE.gamma_multiply(0.45)
    } else {
        Color32::WHITE
    };
    ui.painter().image(
        texture.id(),
        fitted,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        tint,
    );
}

/// The icon of a file, or its thumbnail once there is one.
pub fn file_picture(ui: &Ui, cx: &mut Ctx, entry: &Entry, rect: Rect, thumb: i32, ghost: bool) {
    if thumbs::wanted(entry) {
        if let Some(texture) = cx.thumbs.get(entry, thumb) {
            picture(ui, texture, rect, ghost);
            return;
        }
    }
    let scale = ui.ctx().pixels_per_point();
    let pixels = (rect.width() * scale).round() as u32;
    if let Some(texture) = cx.icons.entry(ui.ctx(), entry, pixels) {
        picture(ui, texture, rect, ghost);
    }
}

/// A file that is cut is drawn faded, as are the ones being dragged.
fn ghost(cx: &Ctx, path: &Path) -> bool {
    cx.dragging.iter().any(|p| p == path)
}

/// Selecting and opening with the pointer, the same in every view.
fn pointer(
    ui: &Ui,
    cx: &mut Ctx,
    pane: &mut Pane,
    at: usize,
    response: &Response,
    listed: &[PathBuf],
) {
    let Some(entry) = pane.rows().get(at).map(|r| r.entry.clone()) else {
        return;
    };
    let listed: Vec<&Path> = listed.iter().map(PathBuf::as_path).collect();
    let (ctrl, shift) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
    let path = entry.path.clone();
    if response.clicked() {
        pane.selection.click(&listed, at, ctrl, shift, cx.multiple);
    }
    if response.double_clicked() && !pane.is_in_trash() {
        cx.events.push(Ev::Open(path.clone()));
    }
    if response.middle_clicked() && entry.is_dir && !pane.is_in_trash() {
        cx.events.push(Ev::OpenInTab(path.clone()));
    }
    if response.secondary_clicked() {
        if !pane.selection.contains(&path) {
            pane.selection.only(&path);
        }
        let at = response
            .interact_pointer_pos()
            .unwrap_or(response.rect.center());
        cx.events.push(Ev::Menu(at, true));
    }
    if response.drag_started_by(egui::PointerButton::Primary) && !pane.is_in_trash() {
        if !pane.selection.contains(&path) {
            pane.selection.only(&path);
        }
        cx.events.push(Ev::Drag);
    }
    if entry.is_dir && !pane.is_in_trash() {
        cx.targets.push(Target {
            rect: response.rect.intersect(ui.clip_rect()),
            into: path,
        });
    }
}

/// The keyboard over the files: arrows move, Enter opens, Home and End go to the ends.
/// `across` is how many items a row holds.
pub fn keys(ui: &Ui, cx: &mut Ctx, pane: &mut Pane, across: usize, page: usize) {
    if !cx.keyboard || pane.rows().is_empty() {
        return;
    }
    let listed: Vec<PathBuf> = pane.rows().iter().map(|r| r.entry.path.clone()).collect();
    let listed: Vec<&Path> = listed.iter().map(PathBuf::as_path).collect();
    let across = across as isize;
    let mut moves: Vec<(isize, bool)> = Vec::new();
    ui.input_mut(|i| {
        let end = listed.len() as isize;
        for (key, step) in [
            (Key::ArrowUp, -across),
            (Key::ArrowDown, across),
            (Key::PageUp, -(page as isize) * across),
            (Key::PageDown, page as isize * across),
            (Key::Home, -end),
            (Key::End, end),
        ]
        .into_iter()
        .chain(
            (across > 1)
                .then_some([(Key::ArrowLeft, -1), (Key::ArrowRight, 1)])
                .into_iter()
                .flatten(),
        ) {
            if i.consume_key(Modifiers::NONE, key) {
                moves.push((step, false));
            } else if i.consume_key(Modifiers::SHIFT, key) {
                moves.push((step, true));
            }
        }
    });
    for (step, shift) in moves {
        let at = pane.selection.step(&listed, step, shift, cx.multiple);
        pane.reveal = Some(at);
    }
    if !pane.is_in_trash() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
        match pane.selected().as_slice() {
            [] => {}
            [one] => cx.events.push(Ev::Open(one.path.clone())),
            _ => cx.events.push(Ev::Act(Act::Open)),
        }
    }
}

/// The empty part of a view: clearing the selection, its menu and the rubber band. `content` is
/// the whole of the list, wherever it is scrolled to.
fn background(
    ui: &Ui,
    cx: &mut Ctx,
    pane: &mut Pane,
    response: &Response,
    content: Pos2,
    layout: Layout,
) {
    let id = Id::unique(("band", pane.id));
    if response.clicked() {
        pane.selection.clear();
    }
    if response.secondary_clicked() {
        pane.selection.clear();
        let at = response.interact_pointer_pos().unwrap_or(content);
        cx.events.push(Ev::Menu(at, false));
    }
    if !cx.multiple {
        return;
    }
    if response.drag_started_by(egui::PointerButton::Primary) {
        let keep = ui.input(|i| i.modifiers.command || i.modifiers.shift);
        if !keep {
            pane.selection.clear();
        }
        let origin = ui.input(|i| i.pointer.press_origin()).unwrap_or(content);
        let band = Band {
            from: origin - content.to_vec2(),
            base: pane.selection.chosen().clone(),
        };
        ui.data_mut(|d| d.insert_temp(id, band));
    }
    let Some(band) = ui.data(|d| d.get_temp::<Band>(id)) else {
        return;
    };
    let Some(now) = ui
        .input(|i| i.pointer.latest_pos())
        .filter(|_| response.dragged())
    else {
        ui.data_mut(|d| d.remove::<Band>(id));
        return;
    };
    let area = Rect::from_two_pos(band.from, now - content.to_vec2());
    let inside: Vec<PathBuf> = layout
        .inside(area, pane.rows().len())
        .into_iter()
        .map(|at| pane.rows()[at].entry.path.clone())
        .collect();
    pane.selection.boxed(&band.base, inside);
    let drawn = area.translate(content.to_vec2());
    let accent = cx.look.color(cx.look.palette.accent_default);
    ui.painter()
        .rect_filled(drawn, CornerRadius::same(4), accent.gamma_multiply(0.15));
    ui.painter().rect_stroke(
        drawn,
        CornerRadius::same(4),
        Stroke::new(1.0, accent),
        StrokeKind::Inside,
    );
    ui.scroll_to_rect(Rect::from_center_size(now, vec2(1.0, 40.0)), None);
    ui.ctx().request_repaint();
}

/// The fill behind an item.
fn highlight(ui: &Ui, cx: &Ctx, rect: Rect, response: &Response, selected: bool) {
    let hover = ui
        .ctx()
        .animate_bool_responsive(response.id, response.hovered());
    let fill = if selected {
        cx.look
            .color(cx.look.palette.accent_default)
            .gamma_multiply(0.22)
    } else {
        row_fill(cx.look, hover, false)
    };
    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
}

/// Scrolls so that the item asked for is in sight.
fn reveal(ui: &Ui, pane: &mut Pane, content: Pos2, layout: Layout) {
    if let Some(at) = pane.reveal.take() {
        ui.scroll_to_rect(layout.rect(at).translate(content.to_vec2()), None);
    }
}

/// The rows of the list from `range` that are in sight.
fn in_sight(viewport: Rect, layout: Layout, items: usize) -> std::ops::Range<usize> {
    let first = (viewport.top() / layout.cell.y).floor().max(0.0) as usize;
    let last = (viewport.bottom() / layout.cell.y).ceil().max(0.0) as usize;
    (first * layout.columns)..(last * layout.columns).min(items)
}

/// Draws a scrolling view of `layout`, each item in sight with `item`.
fn scrolled(
    ui: &mut Ui,
    cx: &mut Ctx,
    pane: &mut Pane,
    salt: (&'static str, u64),
    cell: impl FnOnce(f32) -> Layout,
    item: impl Fn(&mut Ui, &mut Ctx, &mut Pane, usize, Rect, &Response),
) {
    let area = ui.available_rect_before_wrap();
    egui::ScrollArea::vertical()
        .id_salt(salt)
        .auto_shrink(false)
        .show_viewport(ui, |ui, viewport| {
            let layout = cell(ui.available_width());
            let count = pane.rows().len();
            let height = layout.rows(count) as f32 * layout.cell.y + 8.0;
            let content = ui.cursor().min;
            ui.set_height(height.max(viewport.height()));
            keys(
                ui,
                cx,
                pane,
                layout.columns,
                (viewport.height() / layout.cell.y).max(1.0) as usize,
            );
            reveal(ui, pane, content, layout);
            // Behind the items, so that they get the pointer first.
            let back = ui.interact(
                area,
                Id::unique(("files", pane.id)),
                Sense::click_and_drag(),
            );
            background(ui, cx, pane, &back, content, layout);
            let listed: Vec<PathBuf> = pane.rows().iter().map(|r| r.entry.path.clone()).collect();
            for at in in_sight(viewport, layout, count) {
                let rect = layout.rect(at).translate(content.to_vec2());
                let id = Id::unique(("item", pane.id, &listed[at]));
                let response = ui.interact(rect.shrink(1.0), id, Sense::click_and_drag());
                let name = &pane.rows()[at].entry.name;
                let selected = pane.selection.contains(&listed[at]);
                response.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Button, true, selected, name)
                });
                pointer(ui, cx, pane, at, &response, &listed);
                if at < pane.rows().len() {
                    item(ui, cx, pane, at, rect, &response);
                }
            }
        });
}

// ----- the list --------------------------------------------------------------------------

/// The names over the columns of the list; a click on one sorts by it.
fn headings(ui: &mut Ui, cx: &mut Ctx, pane: &Pane) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    let s = pane.settings;
    let right = rect.right() - 12.0;
    let columns = [
        (
            SortKey::Name,
            "Name",
            rect.left() + 12.0,
            rect.right() - MODIFIED - SIZE - 24.0,
        ),
        (
            SortKey::Modified,
            "Modified",
            right - SIZE - MODIFIED,
            right - SIZE,
        ),
        (SortKey::Size, "Size", right - SIZE, right),
    ];
    for (key, label, left, end) in columns {
        let area = Rect::from_x_y_ranges(left - 4.0..=end, rect.y_range());
        let response = ui.interact(
            area,
            Id::unique(("heading", pane.id, label)),
            Sense::click(),
        );
        let sorted = s.sort == key;
        let ink = if sorted || response.hovered() {
            cx.look.ink()
        } else {
            cx.look.quiet()
        };
        let text = tr(label);
        let galley = ui
            .painter()
            .layout_no_wrap(text.to_owned(), cx.look.medium(12.0), ink);
        let width = galley.size().x;
        ui.painter().galley(
            pos2(left, rect.center().y - galley.size().y / 2.0),
            galley,
            ink,
        );
        if sorted {
            let arrow = if s.descending {
                "arrow-down"
            } else {
                "arrow-up"
            };
            let at = Rect::from_center_size(
                pos2(left + width + 10.0, rect.center().y),
                vec2(11.0, 11.0),
            );
            widgets::icon(ui, at, arrow, ink);
        }
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
        if response.clicked() {
            cx.events.push(Ev::Sort(key));
        }
    }
}

fn list(ui: &mut Ui, cx: &mut Ctx, pane: &mut Pane) {
    headings(ui, cx, pane);
    let id = pane.id;
    scrolled(
        ui,
        cx,
        pane,
        ("list", id),
        |width| Layout {
            columns: 1,
            cell: vec2(width, ROW),
        },
        |ui, cx, pane, at, rect, response| {
            let row = &pane.rows()[at];
            let entry = row.entry.clone();
            let place = row.place.clone();
            let selected = pane.selection.contains(&entry.path);
            let faded = ghost(cx, &entry.path);
            highlight(ui, cx, rect.shrink2(vec2(2.0, 1.0)), response, selected);
            let icon =
                Rect::from_center_size(pos2(rect.left() + 28.0, rect.center().y), vec2(28.0, 28.0));
            file_picture(ui, cx, &entry, icon, 96, faded);
            let right = rect.right() - 12.0;
            let name_width = rect.width() - MODIFIED - SIZE - 72.0;
            let left = rect.left() + 50.0;
            let ink = cx.look.ink();
            if place.is_empty() {
                line(
                    ui,
                    pos2(left, rect.center().y),
                    Align2::LEFT_CENTER,
                    &entry.name,
                    cx.look.regular(13.5),
                    ink,
                    name_width,
                );
            } else {
                line(
                    ui,
                    pos2(left, rect.center().y - 8.0),
                    Align2::LEFT_CENTER,
                    &entry.name,
                    cx.look.regular(13.5),
                    ink,
                    name_width,
                );
                line(
                    ui,
                    pos2(left, rect.center().y + 9.0),
                    Align2::LEFT_CENTER,
                    &place,
                    cx.look.regular(11.0),
                    cx.look.faint(),
                    name_width,
                );
            }
            let quiet = cx.look.quiet();
            line(
                ui,
                pos2(right - SIZE - MODIFIED, rect.center().y),
                Align2::LEFT_CENTER,
                &system::modified_text(entry.modified),
                cx.look.regular(12.5),
                quiet,
                MODIFIED - 8.0,
            );
            if !entry.is_dir {
                line(
                    ui,
                    pos2(right - SIZE, rect.center().y),
                    Align2::LEFT_CENTER,
                    &format::size(entry.size),
                    cx.look.regular(12.5),
                    quiet,
                    SIZE,
                );
            }
        },
    );
}

// ----- the grid --------------------------------------------------------------------------

fn grid(ui: &mut Ui, cx: &mut Ctx, pane: &mut Pane) {
    let id = pane.id;
    scrolled(
        ui,
        cx,
        pane,
        ("grid", id),
        |width| {
            let columns = ((width / TILE.x).floor() as usize).max(1);
            Layout {
                columns,
                cell: vec2(width / columns as f32, TILE.y),
            }
        },
        |ui, cx, pane, at, rect, response| {
            let row = &pane.rows()[at];
            let entry = row.entry.clone();
            let place = row.place.clone();
            let selected = pane.selection.contains(&entry.path);
            let faded = ghost(cx, &entry.path);
            let tile = rect.shrink2(vec2(6.0, 4.0));
            highlight(ui, cx, tile, response, selected);
            let icon =
                Rect::from_center_size(pos2(tile.center().x, tile.top() + 54.0), vec2(96.0, 96.0));
            file_picture(ui, cx, &entry, icon, 256, faded);
            let mut job = egui::text::LayoutJob::simple(
                entry.name.clone(),
                cx.look.regular(12.5),
                cx.look.ink(),
                tile.width() - 8.0,
            );
            job.wrap.max_rows = 2;
            job.halign = egui::Align::Center;
            let galley = ui.painter().layout_job(job);
            ui.painter().galley(
                pos2(tile.center().x, icon.bottom() + 6.0),
                galley,
                cx.look.ink(),
            );
            if response.hovered() {
                let text = if place.is_empty() {
                    entry.name
                } else {
                    format!("{place}/{}", entry.name)
                };
                response.clone().on_hover_text(text);
            }
        },
    );
}

// ----- columns ---------------------------------------------------------------------------

/// The folders from home (or the root) down to the one open, without that one.
fn ancestors(dir: &Path, home: &Path) -> Vec<PathBuf> {
    let base = if dir.starts_with(home) {
        home
    } else {
        Path::new("/")
    };
    let mut chain: Vec<PathBuf> = dir
        .ancestors()
        .skip(1)
        .take_while(|a| a.starts_with(base))
        .map(Path::to_path_buf)
        .collect();
    chain.reverse();
    chain
}

/// One row of a column: icon, name and, for folders, the way in.
fn column_row(
    ui: &mut Ui,
    cx: &mut Ctx,
    entry: &Entry,
    selected: bool,
    quiet: bool,
    id: Id,
    rect: Rect,
) -> Response {
    let response = ui.interact(rect.shrink(1.0), id, Sense::click_and_drag());
    let hover = ui
        .ctx()
        .animate_bool_responsive(response.id, response.hovered());
    let fill = if selected && !quiet {
        cx.look
            .color(cx.look.palette.accent_default)
            .gamma_multiply(0.22)
    } else {
        row_fill(cx.look, hover, selected)
    };
    ui.painter()
        .rect_filled(rect.shrink2(vec2(4.0, 1.0)), CornerRadius::same(7), fill);
    let icon = Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(20.0, 20.0));
    file_picture(ui, cx, entry, icon, 64, ghost(cx, &entry.path));
    let width = rect.width() - 56.0;
    line(
        ui,
        pos2(rect.left() + 36.0, rect.center().y),
        Align2::LEFT_CENTER,
        &entry.name,
        cx.look.regular(13.0),
        cx.look.ink(),
        width,
    );
    if entry.is_dir {
        let at =
            Rect::from_center_size(pos2(rect.right() - 14.0, rect.center().y), vec2(11.0, 11.0));
        widgets::icon(ui, at, "chevron-right", cx.look.faint());
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, true, selected, &entry.name)
    });
    response
}

/// What the columns view keeps of the folders it shows beside the open one.
#[derive(Default)]
pub struct Listings {
    read: std::collections::HashMap<PathBuf, Vec<Entry>>,
    hidden: bool,
}

impl Listings {
    /// Forgets the listings, so that they are read again.
    pub fn forget(&mut self) {
        self.read.clear();
    }

    fn of(&mut self, dir: &Path, hidden: bool) -> Vec<Entry> {
        if self.hidden != hidden {
            self.hidden = hidden;
            self.read.clear();
        }
        if self.read.len() > 64 {
            self.read.clear();
        }
        self.read
            .entry(dir.to_path_buf())
            .or_insert_with(|| {
                let mut entries = archivador_core::entry::read_dir(dir).unwrap_or_default();
                entries.retain(|e| archivador_core::entry::matches(e, hidden, ""));
                entries.sort_by(|a, b| archivador_core::entry::compare(a, b, SortKey::Name, false));
                entries
            })
            .clone()
    }
}

/// A column of a folder that is not the open one: `current` is the child that leads on.
fn side_column(
    ui: &mut Ui,
    cx: &mut Ctx,
    listings: &mut Listings,
    pane: &mut Pane,
    dir: &Path,
    current: Option<&Path>,
    width: f32,
) {
    let entries = listings.of(dir, pane.settings.show_hidden);
    let height = ui.available_height();
    ui.allocate_ui(vec2(width, height), |ui| {
        ui.set_width(width);
        egui::ScrollArea::vertical()
            .id_salt(("column", pane.id, dir))
            .auto_shrink(false)
            .show_rows(ui, COLUMN_ROW, entries.len(), |ui, range| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for entry in &entries[range] {
                    let (rect, _) = ui.allocate_exact_size(vec2(width, COLUMN_ROW), Sense::hover());
                    let here = current == Some(entry.path.as_path());
                    let id = Id::unique(("side", pane.id, &entry.path));
                    let response = column_row(ui, cx, entry, here, true, id, rect);
                    if response.clicked() {
                        if entry.is_dir {
                            cx.events.push(Ev::Go(entry.path.clone()));
                        } else {
                            cx.events.push(Ev::Go(dir.to_path_buf()));
                            pane.select_after_load(vec![entry.path.clone()]);
                        }
                    }
                    if entry.is_dir {
                        cx.targets.push(Target {
                            rect: response.rect.intersect(ui.clip_rect()),
                            into: entry.path.clone(),
                        });
                    }
                }
            });
    });
    divider(ui, cx);
}

fn divider(ui: &mut Ui, cx: &Ctx) {
    let (rect, _) = ui.allocate_exact_size(vec2(1.0, ui.available_height()), Sense::hover());
    ui.painter().rect_filled(
        rect,
        0.0,
        cx.look
            .color(cx.look.palette.border_default)
            .gamma_multiply(0.6),
    );
}

/// What is selected, seen: the content of a folder, or a card of a file.
fn preview(ui: &mut Ui, cx: &mut Ctx, listings: &mut Listings, pane: &mut Pane) {
    let selected = pane.selected();
    let height = ui.available_height();
    ui.allocate_ui(vec2(PREVIEW, height), |ui| {
        ui.set_width(PREVIEW);
        match selected.as_slice() {
            [] => {}
            [one] if one.is_dir => {
                let entries = listings.of(&one.path, pane.settings.show_hidden);
                egui::ScrollArea::vertical()
                    .id_salt(("preview", pane.id))
                    .auto_shrink(false)
                    .show_rows(ui, COLUMN_ROW, entries.len(), |ui, range| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for entry in &entries[range] {
                            let (rect, _) =
                                ui.allocate_exact_size(vec2(PREVIEW, COLUMN_ROW), Sense::hover());
                            let id = Id::unique(("peek", pane.id, &entry.path));
                            if column_row(ui, cx, entry, false, true, id, rect).clicked() {
                                cx.events.push(Ev::Go(one.path.clone()));
                                pane.select_after_load(vec![entry.path.clone()]);
                            }
                        }
                    });
            }
            [one] => card(ui, cx, one),
            many => {
                let total: u64 = many.iter().filter(|e| !e.is_dir).map(|e| e.size).sum();
                let text = format!(
                    "{}\n{}",
                    crate::i18n::items(many.len()),
                    format::size(total)
                );
                widgets::empty(ui, cx.look, ui.max_rect(), "copy", &text);
            }
        }
    });
}

fn card(ui: &mut Ui, cx: &mut Ctx, entry: &Entry) {
    ui.vertical_centered(|ui| {
        ui.add_space(24.0);
        let (rect, _) = ui.allocate_exact_size(vec2(PREVIEW - 40.0, 180.0), Sense::hover());
        let big = Rect::from_center_size(rect.center(), vec2(180.0, 180.0));
        if thumbs::wanted(entry) {
            file_picture(ui, cx, entry, rect, 512, false);
        } else {
            file_picture(ui, cx, entry, big.shrink(26.0), 256, false);
        }
        ui.add_space(10.0);
        ui.add(
            egui::Label::new(egui::RichText::new(&entry.name).font(cx.look.medium(14.0))).wrap(),
        );
        let kind = gio::content_type_get_description(&thumbs::content_type(&entry.name));
        ui.label(egui::RichText::new(kind.as_str()).color(cx.look.quiet()));
        let facts = format!(
            "{} · {}",
            format::size(entry.size),
            system::modified_text(entry.modified)
        );
        ui.label(egui::RichText::new(facts).color(cx.look.faint()));
        ui.add_space(14.0);
        let shared = cx.look.shared();
        if nodalia_theme::creator::primary_button(ui, &shared, tr("Open"), true).clicked() {
            cx.events.push(Ev::Open(entry.path.clone()));
        }
        ui.add_space(6.0);
        if nodalia_theme::creator::secondary_button(ui, &shared, tr("More information"), true)
            .clicked()
        {
            cx.events.push(Ev::Act(Act::Properties));
        }
    });
}

fn columns(ui: &mut Ui, cx: &mut Ctx, listings: &mut Listings, pane: &mut Pane) {
    let dir = pane.dir().to_path_buf();
    let chain = if pane.is_in_trash() || pane.is_virtual() {
        Vec::new()
    } else {
        ancestors(&dir, &system::home())
    };
    egui::ScrollArea::horizontal()
        .id_salt(("columns", pane.id))
        .auto_shrink(false)
        // A new folder shows its own column and the preview.
        .stick_to_right(true)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.horizontal_top(|ui| {
                for (at, folder) in chain.iter().enumerate() {
                    let next = chain.get(at + 1).unwrap_or(&dir);
                    side_column(ui, cx, listings, pane, folder, Some(next), 200.0);
                }
                let height = ui.available_height();
                ui.allocate_ui(vec2(COLUMN, height), |ui| {
                    ui.set_width(COLUMN);
                    let id = pane.id;
                    scrolled(
                        ui,
                        cx,
                        pane,
                        ("current", id),
                        |_| Layout {
                            columns: 1,
                            cell: vec2(COLUMN, COLUMN_ROW),
                        },
                        |ui, cx, pane, at, rect, _| {
                            let entry = pane.rows()[at].entry.clone();
                            let selected = pane.selection.contains(&entry.path);
                            let id = Id::unique(("drawn", pane.id, &entry.path));
                            // The item above already answers the pointer: this only draws.
                            column_row_painted(ui, cx, &entry, selected, id, rect);
                        },
                    );
                });
                divider(ui, cx);
                preview(ui, cx, listings, pane);
            });
        });
}

fn column_row_painted(
    ui: &mut Ui,
    cx: &mut Ctx,
    entry: &Entry,
    selected: bool,
    id: Id,
    rect: Rect,
) {
    let hover = ui
        .input(|i| i.pointer.hover_pos())
        .is_some_and(|p| rect.contains(p) && ui.clip_rect().contains(p));
    let hover = ui.ctx().animate_bool_responsive(id, hover);
    let fill = if selected {
        cx.look
            .color(cx.look.palette.accent_default)
            .gamma_multiply(0.22)
    } else {
        row_fill(cx.look, hover, false)
    };
    ui.painter()
        .rect_filled(rect.shrink2(vec2(4.0, 1.0)), CornerRadius::same(7), fill);
    let icon = Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(20.0, 20.0));
    file_picture(ui, cx, entry, icon, 64, ghost(cx, &entry.path));
    line(
        ui,
        pos2(rect.left() + 36.0, rect.center().y),
        Align2::LEFT_CENTER,
        &entry.name,
        cx.look.regular(13.0),
        cx.look.ink(),
        rect.width() - 56.0,
    );
    if entry.is_dir {
        let at =
            Rect::from_center_size(pos2(rect.right() - 14.0, rect.center().y), vec2(11.0, 11.0));
        widgets::icon(ui, at, "chevron-right", cx.look.faint());
    }
}

/// Draws the pane's files in `rect`, or why there are none.
pub fn show(ui: &mut Ui, cx: &mut Ctx, listings: &mut Listings, pane: &mut Pane, rect: Rect) {
    let mut child = ui.new_child(UiBuilder::new().id_salt(("pane", pane.id)).max_rect(rect));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    let ui = &mut child;
    // Drops on the empty part go into the open folder.
    if !pane.is_virtual() {
        cx.targets.push(Target {
            rect,
            into: pane.dir().to_path_buf(),
        });
    }
    if let Some(empty) = pane.empty() {
        let back = ui.interact(rect, Id::unique(("files", pane.id)), Sense::click());
        if back.clicked() {
            pane.selection.clear();
        }
        if back.secondary_clicked() {
            let at = back.interact_pointer_pos().unwrap_or(rect.center());
            cx.events.push(Ev::Menu(at, false));
        }
        if let Some((icon, text)) = Pane::empty_words(&empty) {
            widgets::empty(ui, cx.look, rect, icon, &text);
        }
        return;
    }
    match pane.settings.view {
        View::List => list(ui, cx, pane),
        View::Grid => grid(ui, cx, pane),
        View::Columns => columns(ui, cx, listings, pane),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_takes_the_items_it_touches() {
        let grid = Layout {
            columns: 3,
            cell: vec2(100.0, 100.0),
        };
        let area = Rect::from_min_max(pos2(50.0, 50.0), pos2(150.0, 150.0));
        assert_eq!(grid.inside(area, 9), [0, 1, 3, 4]);
        assert_eq!(grid.inside(area, 2), [0, 1]);
        assert_eq!(grid.rows(7), 3);
    }

    #[test]
    fn columns_start_at_home_or_the_root() {
        let home = Path::new("/home/a");
        assert_eq!(
            ancestors(Path::new("/home/a/x/y"), home),
            [PathBuf::from("/home/a"), PathBuf::from("/home/a/x")]
        );
        assert_eq!(
            ancestors(Path::new("/usr/share"), home),
            [PathBuf::from("/"), PathBuf::from("/usr")]
        );
        assert!(ancestors(home, home).is_empty());
    }
}
