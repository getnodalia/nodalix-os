// SPDX-License-Identifier: GPL-3.0-or-later
//! The dock's per-output window chooser. Only the visible page needs titles.
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, Ui, pos2, vec2};
use nodalia_theme::{Palette, for_egui::color};
use nodalix_shell::{theme, windows::Window};

use crate::{model::Item, view::Click};

const PAGE: usize = 5;
const ROW: f32 = 32.0;
const INSET: f32 = 5.0;
const GAP: f32 = 8.0;

#[derive(Clone, Copy)]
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

    pub fn show_trash(self, ui: &Ui, palette: &Palette, full: bool) -> Option<Click> {
        ui.painter().add(theme::material(
            ui.ctx(),
            self.rect,
            14,
            palette.surface_raised,
            theme::Finish::Notice,
            1.0,
        ));
        for (i, (text, action)) in [
            ("Abrir papelera", Click::Trash),
            ("Vaciar papelera…", Click::AskEmpty),
        ]
        .into_iter()
        .enumerate()
        {
            let enabled = i == 0 || full;
            let row = self.row(i);
            if enabled {
                let hit = ui.interact(row, ui.scope_id().with(("trash", i)), Sense::click());
                highlight(ui, palette, &hit);
                if hit.clicked() {
                    return Some(action);
                }
            }
            ui.painter().text(
                row.left_center() + vec2(12., 0.),
                Align2::LEFT_CENTER,
                text,
                FontId::proportional(13.),
                color(if enabled {
                    palette.text_primary
                } else {
                    palette.text_tertiary
                }),
            );
        }
        None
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

    pub fn row(self, n: usize) -> Rect {
        let inside = self.rect.shrink(INSET);
        Rect::from_min_size(
            inside.min + vec2(0.0, n as f32 * ROW),
            vec2(inside.width(), ROW),
        )
    }

    pub fn show(
        self,
        ui: &Ui,
        palette: &Palette,
        item: &Item,
        windows: &[Window],
        page: &mut usize,
    ) -> Option<Click> {
        let painter = ui.painter();
        painter.add(theme::material(
            ui.ctx(),
            self.rect,
            14,
            palette.surface_raised,
            theme::Finish::Notice,
            1.0,
        ));
        let menu = ui.scope_id().with(("dock-menu", &item.id));
        let start = self.page * PAGE;
        *page = self.page;
        for (i, &id) in item.windows.iter().skip(start).take(self.rows).enumerate() {
            let Some(window) = windows.iter().find(|win| win.id == id) else {
                continue;
            };
            let row = self.row(i);
            let hit = ui.interact(row, menu.with(("window", id)), Sense::click());
            highlight(ui, palette, &hit);
            if window.active {
                painter.circle_filled(
                    row.left_center() + vec2(9.0, 0.0),
                    3.0,
                    color(palette.accent_default),
                );
            }
            let mut job = egui::text::LayoutJob::simple_singleline(
                window.name(),
                FontId::proportional(13.0),
                color(palette.text_primary),
            );
            job.wrap.max_width = (row.width() - 26.0).max(1.0);
            job.wrap.max_rows = 1;
            job.wrap.break_anywhere = true;
            let title = painter.layout_job(job);
            painter.galley(
                row.left_center() + vec2(18.0, -title.size().y / 2.0),
                title,
                Color32::PLACEHOLDER,
            );
            if hit.clicked() {
                return Some(Click::Window(id));
            }
        }
        if self.pages > 1 {
            let row = self.row(self.rows);
            painter.text(
                row.center(),
                Align2::CENTER_CENTER,
                format!("{} / {}", self.page + 1, self.pages),
                FontId::proportional(12.0),
                color(palette.text_secondary),
            );
            for next in [false, true] {
                let enabled = if next {
                    self.page + 1 < self.pages
                } else {
                    self.page > 0
                };
                let x = if next {
                    row.right() - 18.0
                } else {
                    row.left() + 18.0
                };
                let area = Rect::from_center_size(pos2(x, row.center().y), vec2(36.0, ROW));
                let hit = ui.interact(area, menu.with(("page", next)), Sense::click());
                if enabled {
                    highlight(ui, palette, &hit);
                    if hit.clicked() {
                        *page = if next { self.page + 1 } else { self.page - 1 };
                        ui.ctx().request_repaint();
                    }
                }
                let ink = if enabled {
                    palette.text_primary
                } else {
                    palette.border_default
                };
                let dir = if next { 1.0 } else { -1.0 };
                for y in [-4.0, 4.0] {
                    painter.line_segment(
                        [
                            area.center() + vec2(-dir * 2.0, y),
                            area.center() + vec2(dir * 2.0, 0.0),
                        ],
                        Stroke::new(1.6, color(ink)),
                    );
                }
            }
        }
        if item.entry.is_some() {
            let row = self.row(self.rows + usize::from(self.pages > 1));
            if self.rows > 0 {
                painter.hline(
                    row.shrink(8.0).x_range(),
                    row.top(),
                    Stroke::new(1.0, color(palette.border_default)),
                );
            }
            let hit = ui.interact(row, menu.with("pin"), Sense::click());
            highlight(ui, palette, &hit);
            let text = if item.pinned {
                "Quitar del dock"
            } else {
                "Fijar en el dock"
            };
            painter.text(
                row.center(),
                Align2::CENTER_CENTER,
                text,
                FontId::proportional(13.0),
                color(palette.text_primary),
            );
            if hit.clicked() {
                return Some(Click::Pin(self.index));
            }
        }
        None
    }
}

fn highlight(ui: &Ui, palette: &Palette, hit: &egui::Response) {
    if hit.hovered() {
        ui.painter()
            .rect_filled(hit.rect.shrink(1.0), 9.0, color(palette.control_bg_hover));
    }
}
