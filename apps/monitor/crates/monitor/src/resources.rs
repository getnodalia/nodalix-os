//! CPU, memory, network and disk graphs: the cards of the first page and the strip of small
//! ones above the process table.

use std::collections::VecDeque;

use monitor_core::format_bytes;
use nodalix_nui::theme::Look;
use nodalix_nui::ui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, Frame, Margin, Rect, Sense, Ui, WidgetInfo,
};

use crate::graph;
use crate::i18n::tr;
use crate::sampler::{push, Snapshot};

/// The least the top of the network graphs stands for, so an idle link is not a flat roof.
const NET_FLOOR: f64 = 100.0 * 1024.0;
const DISK_FLOOR: f64 = 1024.0 * 1024.0;

/// What the graphs draw: the newest reading and the last minute of each measure.
#[derive(Default)]
pub struct History {
    pub cpu: VecDeque<f64>,
    pub memory: VecDeque<f64>,
    pub swap: VecDeque<f64>,
    pub down: VecDeque<f64>,
    pub up: VecDeque<f64>,
    pub network: VecDeque<f64>,
    pub read: VecDeque<f64>,
    pub write: VecDeque<f64>,
    pub disk: VecDeque<f64>,
    pub cpu_total: f64,
    pub cores: Vec<(u32, f64)>,
    pub mem: monitor_core::mem::Memory,
    pub net_rate: (f64, f64),
    pub disk_rate: (f64, f64),
}

impl History {
    pub fn add(&mut self, s: &Snapshot) {
        push(&mut self.cpu, s.cpu_total);
        push(&mut self.memory, s.memory.fraction());
        push(&mut self.swap, s.memory.swap_fraction());
        push(&mut self.down, s.net.0);
        push(&mut self.up, s.net.1);
        push(&mut self.network, s.net.0 + s.net.1);
        push(&mut self.read, s.disk.0);
        push(&mut self.write, s.disk.1);
        push(&mut self.disk, s.disk.0 + s.disk.1);
        self.cpu_total = s.cpu_total;
        self.cores.clone_from(&s.cores);
        self.mem = s.memory;
        self.net_rate = s.net;
        self.disk_rate = s.disk;
    }
}

fn percent(fraction: f64) -> String {
    format!("{:.0} %", fraction * 100.0)
}

fn rate(name: &str, bytes: f64) -> String {
    format!("{name}  {}/s", format_bytes(bytes as u64))
}

/// "of 15.7 GiB · 4 %": what the big number is a share of.
fn usage_detail(used: u64, total: u64) -> String {
    let percent = if total == 0 {
        0.0
    } else {
        used as f64 * 100.0 / total as f64
    };
    format!("{} {} · {:.0} %", tr("of"), format_bytes(total), percent)
}

/// How many bars go on a row: as many rows as eight columns need, then the columns that spread
/// the cores evenly over them, so twelve cores are two rows of six and not five and five and two.
fn core_columns(cores: usize) -> usize {
    let rows = cores.div_ceil(8).max(1);
    cores.div_ceil(rows).max(1)
}

fn card<R>(ui: &mut Ui, look: &Look, title: &str, note: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::NONE
        .fill(look.color(look.palette.surface_panel))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal(|ui| {
                ui.label(
                    ui::RichText::new(title.to_uppercase())
                        .font(look.strong(11.0))
                        .color(look.quiet()),
                );
                if !note.is_empty() {
                    ui.add(
                        ui::Label::new(
                            ui::RichText::new(note)
                                .font(look.regular(12.0))
                                .color(look.faint()),
                        )
                        .truncate(),
                    );
                }
            });
            add(ui)
        })
        .inner
}

fn big(ui: &mut Ui, look: &Look, text: &str) {
    ui.label(
        ui::RichText::new(text)
            .font(look.strong(28.0))
            .color(look.ink()),
    );
}

fn dim(ui: &mut Ui, look: &Look, text: &str) {
    ui.label(
        ui::RichText::new(text)
            .font(look.regular(12.5))
            .color(look.quiet()),
    );
}

/// A graph `height` tall across the width left, named for those who cannot see it.
fn graph_space(ui: &mut Ui, name: &str, value: &str, height: f32) -> Rect {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let label = format!("{name}: {value}");
    response.widget_info(|| WidgetInfo::labeled(ui::Role::Image, true, label.as_str()));
    rect
}

fn bar(ui: &Ui, look: &Look, rect: Rect, fraction: f64) {
    let round = CornerRadius::same((rect.height() / 2.0) as u8);
    ui.painter()
        .rect_filled(rect, round, look.color(look.palette.control_bg_pressed));
    let width = rect.width() * fraction.clamp(0.0, 1.0) as f32;
    if width > 0.0 {
        let filled = Rect::from_min_size(rect.min, vec2(width.max(rect.height()), rect.height()));
        ui.painter()
            .rect_filled(filled, round, look.color(look.palette.accent_default));
    }
}

fn cores(ui: &mut Ui, look: &Look, cores: &[(u32, f64)]) {
    dim(ui, look, &format!("{}: {}", tr("Cores"), cores.len()));
    let columns = core_columns(cores.len());
    let gap = 12.0;
    let cell = ((ui.available_width() - gap * (columns - 1) as f32) / columns as f32).max(40.0);
    for row in cores.chunks(columns) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
        for (at, (id, usage)) in row.iter().enumerate() {
            let left = rect.left() + at as f32 * (cell + gap);
            let area = Rect::from_min_size(pos2(left, rect.top()), vec2(cell, rect.height()));
            ui.painter().text(
                pos2(area.left() + 16.0, area.center().y),
                Align2::RIGHT_CENTER,
                (id + 1).to_string(),
                look.regular(11.5),
                look.quiet(),
            );
            let track = Rect::from_min_max(
                pos2(area.left() + 24.0, area.center().y - 3.0),
                pos2(area.right(), area.center().y + 3.0),
            );
            bar(ui, look, track, *usage);
            let name = format!("{} {}: {}", tr("CPU"), id + 1, percent(*usage));
            let response = ui.interact(area, ui.scope_id().with(("core", *id)), Sense::hover());
            response.widget_info(|| {
                WidgetInfo::labeled(ui::Role::ProgressIndicator, true, name.as_str())
            });
            response.on_hover_text(name);
        }
    }
}

fn shade(look: &Look, which: usize) -> Color32 {
    let p = &look.palette;
    look.color(
        [
            p.accent_default,
            p.status_success_fg,
            p.status_warning_fg,
            p.status_info_fg,
        ][which],
    )
}

const ACCENT: usize = 0;
const SUCCESS: usize = 1;
const WARNING: usize = 2;
const INFO: usize = 3;

/// Two cards side by side.
fn pair(ui: &mut Ui, left: impl FnOnce(&mut Ui), right: impl FnOnce(&mut Ui)) {
    ui.columns(2, |columns| {
        if let [a, b] = columns {
            left(a);
            right(b);
        }
    });
}

/// The first page.
pub fn show(ui: &mut Ui, look: &Look, h: &History, model: &str) {
    ui.spacing_mut().item_spacing = vec2(12.0, 12.0);
    let total = percent(h.cpu_total);
    card(ui, look, tr("CPU"), model, |ui| {
        big(ui, look, &total);
        let rect = graph_space(ui, tr("CPU"), &total, 96.0);
        graph::paint(ui, rect, &h.cpu, 1.0, shade(look, ACCENT), true);
        cores(ui, look, &h.cores);
    });
    let m = &h.mem;
    pair(
        ui,
        |ui| {
            card(ui, look, tr("Memory"), "", |ui| {
                let used = format_bytes(m.used());
                big(ui, look, &used);
                dim(ui, look, &usage_detail(m.used(), m.total));
                let rect = graph_space(ui, tr("Memory"), &used, 64.0);
                graph::paint(ui, rect, &h.memory, 1.0, shade(look, SUCCESS), true);
            });
        },
        |ui| {
            card(ui, look, tr("Swap"), "", |ui| {
                let (used, detail) = if m.swap_total == 0 {
                    ("—".to_string(), tr("This system has no swap").to_string())
                } else {
                    (
                        format_bytes(m.swap_used()),
                        usage_detail(m.swap_used(), m.swap_total),
                    )
                };
                big(ui, look, &used);
                dim(ui, look, &detail);
                if m.swap_total == 0 {
                    // Nothing to draw; the room is kept so the two cards stay level.
                    ui.allocate_space(vec2(ui.available_width(), 64.0));
                } else {
                    let rect = graph_space(ui, tr("Swap"), &used, 64.0);
                    graph::paint(ui, rect, &h.swap, 1.0, shade(look, WARNING), true);
                }
            });
        },
    );
    // One scale for both lines of a card.
    let net_top = graph::peak(&h.down).max(graph::peak(&h.up)).max(NET_FLOOR);
    let disk_top = graph::peak(&h.read)
        .max(graph::peak(&h.write))
        .max(DISK_FLOOR);
    let two = |ui: &mut Ui,
               title: &str,
               names: (&str, &str),
               rates: (f64, f64),
               lines: (&VecDeque<f64>, &VecDeque<f64>),
               top: f64| {
        card(ui, look, title, "", |ui| {
            let first = rate(names.0, rates.0);
            let second = rate(names.1, rates.1);
            dim(ui, look, &first);
            dim(ui, look, &second);
            let rect = graph_space(ui, title, &format!("{first}, {second}"), 80.0);
            graph::paint(ui, rect, lines.0, top, shade(look, INFO), true);
            graph::paint(ui, rect, lines.1, top, shade(look, WARNING), false);
        });
    };
    pair(
        ui,
        |ui| {
            two(
                ui,
                tr("Network"),
                (tr("Download"), tr("Upload")),
                h.net_rate,
                (&h.down, &h.up),
                net_top,
            );
        },
        |ui| {
            two(
                ui,
                tr("Disk"),
                (tr("Read"), tr("Write")),
                h.disk_rate,
                (&h.read, &h.write),
                disk_top,
            );
        },
    );
}

/// The strip of small graphs above the process table: what the machine is doing at a glance.
pub fn summary(ui: &mut Ui, look: &Look, rect: Rect, h: &History) {
    let gap = 12.0;
    let width = (rect.width() - 3.0 * gap) / 4.0;
    let tiles: [(&str, String, &VecDeque<f64>, f64, usize); 4] = [
        (tr("CPU"), percent(h.cpu_total), &h.cpu, 1.0, ACCENT),
        (
            tr("Memory"),
            percent(h.mem.fraction()),
            &h.memory,
            1.0,
            SUCCESS,
        ),
        (
            tr("Network"),
            format!("{} {}/s", tr("Download"), format_bytes(h.net_rate.0 as u64)),
            &h.network,
            graph::peak(&h.network).max(NET_FLOOR),
            INFO,
        ),
        (
            tr("Disk"),
            format!("{} {}/s", tr("Read"), format_bytes(h.disk_rate.0 as u64)),
            &h.disk,
            graph::peak(&h.disk).max(DISK_FLOOR),
            WARNING,
        ),
    ];
    for (at, (title, value, data, max, ink)) in tiles.into_iter().enumerate() {
        let tile = Rect::from_min_size(
            pos2(rect.left() + at as f32 * (width + gap), rect.top()),
            vec2(width, rect.height()),
        );
        ui.painter().rect_filled(
            tile,
            CornerRadius::same(12),
            look.color(look.palette.surface_panel),
        );
        let inner = tile.shrink2(vec2(14.0, 10.0));
        let painter = ui.painter().with_clip_rect(inner);
        painter.text(
            inner.min,
            Align2::LEFT_TOP,
            title.to_uppercase(),
            look.strong(11.0),
            look.quiet(),
        );
        painter.text(
            inner.min + vec2(0.0, 17.0),
            Align2::LEFT_TOP,
            &value,
            look.strong(17.0),
            look.ink(),
        );
        let graph = Rect::from_min_max(pos2(inner.left(), inner.top() + 42.0), inner.max);
        graph::paint(ui, graph, data, max, shade(look, ink), false);
        let label = format!("{title}: {value}");
        ui.interact(tile, ui.scope_id().with(("tile", at)), Sense::hover())
            .widget_info(|| WidgetInfo::labeled(ui::Role::Label, true, label.as_str()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cores_fill_even_rows() {
        assert_eq!(core_columns(0), 1);
        assert_eq!(core_columns(4), 4);
        assert_eq!(core_columns(8), 8);
        assert_eq!(core_columns(12), 6);
        assert_eq!(core_columns(16), 8);
        assert_eq!(core_columns(20), 7);
    }

    #[test]
    fn the_detail_says_how_much_of_the_total_is_used() {
        assert!(usage_detail(1024 * 1024, 4 * 1024 * 1024).ends_with("25 %"));
        // No total (no swap) is not a division by zero.
        assert!(usage_detail(0, 0).ends_with("0 %"));
    }
}
