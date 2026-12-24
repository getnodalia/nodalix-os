//! Tables drawn as tables. Their lines keep their room in the text field with nothing in it, and
//! the grid is painted over that room; the line being written brings the table back as it is.

use std::sync::Arc;

use nodalix_nui::theme::Look;
use nodalix_nui::ui::text::LayoutJob;
use nodalix_nui::ui::{self, pos2, vec2, Galley, Pos2, Rect, Stroke, Ui};
use notas_core::markdown::Style;
use notas_core::table::{self, Align, Table};

use crate::editor::append_line;

/// Room around the words of a cell.
const PAD: ui::Vec2 = vec2(10.0, 5.0);
/// The line of dashes takes next to nothing.
const RULE: f32 = 1.0;

/// A table laid out to the width it has.
pub struct Grid {
    pub table: Table,
    widths: Vec<f32>,
    cells: Vec<Vec<Arc<Galley>>>,
    heights: Vec<f32>,
    /// Where it was last painted.
    pub rect: Rect,
    tops: Vec<f32>,
}

/// The columns' widths within `room`: each as wide as its words ask while they all fit; else the
/// narrow ones keep theirs and the others share what is left.
fn share(mut wanted: Vec<f32>, room: f32) -> Vec<f32> {
    if wanted.iter().sum::<f32>() <= room {
        return wanted;
    }
    let mut order: Vec<usize> = (0..wanted.len()).collect();
    order.sort_by(|a, b| wanted[*a].total_cmp(&wanted[*b]));
    let mut left = room;
    for (done, column) in order.iter().enumerate() {
        let fair = left / (wanted.len() - done) as f32;
        wanted[*column] = wanted[*column].min(fair);
        left -= wanted[*column];
    }
    wanted
}

fn words(ui: &Ui, look: &Look, cell: &str, header: bool, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::default();
    let lead = header.then_some(Style::Bold);
    append_line(&mut job, &cell.replace("\\|", "|"), look, lead, false);
    job.wrap.max_width = width;
    ui.fonts_mut(|f| f.layout_job(job))
}

/// The grids of the tables of `text` that are not being written on line `written`.
pub fn grids(ui: &Ui, look: &Look, text: &str, width: f32, written: Option<usize>) -> Vec<Grid> {
    if !text.contains('|') {
        return Vec::new();
    }
    table::tables(text)
        .into_iter()
        .filter(|t| !written.is_some_and(|line| (t.from..t.to).contains(&line)))
        .map(|table| Grid::lay(ui, look, table, width))
        .collect()
}

impl Grid {
    fn lay(ui: &Ui, look: &Look, table: Table, width: f32) -> Self {
        let columns = table.aligns.len();
        let wanted = (0..columns)
            .map(|column| {
                table
                    .rows
                    .iter()
                    .enumerate()
                    .map(|(row, cells)| {
                        words(ui, look, &cells[column], row == 0, f32::INFINITY)
                            .size()
                            .x
                    })
                    .fold(look.size(48.0), f32::max)
                    .ceil()
                    + PAD.x * 2.0
            })
            .collect();
        let widths = share(wanted, width);
        let cells: Vec<Vec<Arc<Galley>>> = table
            .rows
            .iter()
            .enumerate()
            .map(|(row, cells)| {
                cells
                    .iter()
                    .zip(&widths)
                    .map(|(cell, width)| {
                        words(ui, look, cell, row == 0, (width - PAD.x * 2.0).max(8.0))
                    })
                    .collect()
            })
            .collect();
        let heights = cells
            .iter()
            .map(|row| {
                row.iter()
                    .map(|g| g.size().y)
                    .fold(look.size(22.0), f32::max)
                    .ceil()
                    + PAD.y * 2.0
            })
            .collect();
        Self {
            table,
            widths,
            cells,
            heights,
            rect: Rect::NOTHING,
            tops: Vec::new(),
        }
    }

    /// The height each of its lines keeps.
    pub fn room(&self) -> impl Iterator<Item = (usize, f32)> + '_ {
        let rule = std::iter::once((self.table.from + 1, RULE));
        self.heights
            .iter()
            .enumerate()
            .map(|(row, height)| (table::line_of_row(&self.table, row), *height))
            .chain(rule)
    }

    /// Paints it over the room of its lines; `top` says where a line of the text is.
    pub fn paint(&mut self, ui: &Ui, look: &Look, left: f32, top: impl Fn(usize) -> f32) {
        self.tops = (0..self.heights.len())
            .map(|row| top(table::line_of_row(&self.table, row)))
            .collect();
        let width: f32 = self.widths.iter().sum();
        let bottom = self
            .tops
            .last()
            .zip(self.heights.last())
            .map_or(0.0, |(t, h)| t + h);
        self.rect = Rect::from_min_max(pos2(left, self.tops[0]), pos2(left + width, bottom));
        if !ui.is_rect_visible(self.rect) {
            return;
        }
        let line = Stroke::new(1.0, look.color(look.palette.border_subtle));
        let under = self.tops.get(1).map_or(bottom, |t| *t);
        let header = Rect::from_min_max(self.rect.min, pos2(left + width, under));
        let corners = ui::CornerRadius {
            nw: 9,
            ne: 9,
            sw: 0,
            se: 0,
        };
        ui.painter()
            .rect_filled(header, corners, look.color(look.palette.surface_sunken));
        for y in self.tops.iter().skip(1) {
            ui.painter().hline(self.rect.x_range(), *y, line);
        }
        let mut x = left;
        for width in self.widths.iter().take(self.widths.len() - 1) {
            x += width;
            ui.painter().vline(x, self.rect.y_range(), line);
        }
        ui.painter()
            .rect_stroke(self.rect, 9.0, line, ui::StrokeKind::Middle);
        for (row, y) in self.cells.iter().zip(&self.tops) {
            let mut x = left;
            for ((cell, width), align) in row.iter().zip(&self.widths).zip(&self.table.aligns) {
                let spare = width - PAD.x * 2.0 - cell.size().x;
                let shift = match align {
                    Align::Start => 0.0,
                    Align::Centre => spare / 2.0,
                    Align::End => spare,
                };
                let at = pos2(x + PAD.x + shift, y + PAD.y);
                ui.painter().galley(at, cell.clone(), look.ink());
                x += width;
            }
        }
    }

    /// The row and column under `pos`.
    pub fn cell_at(&self, pos: Pos2) -> Option<(usize, usize)> {
        if !self.rect.contains(pos) {
            return None;
        }
        let row = self.tops.iter().rposition(|t| *t <= pos.y)?;
        let mut x = self.rect.left();
        let column = self.widths.iter().position(|width| {
            x += width;
            pos.x <= x
        })?;
        Some((row, column))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_share_the_room_there_is() {
        assert_eq!(share(vec![50.0, 80.0], 200.0), [50.0, 80.0]);
        assert_eq!(share(vec![400.0, 60.0, 300.0], 300.0), [120.0, 60.0, 120.0]);
    }
}
