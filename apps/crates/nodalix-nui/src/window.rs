//! The window: its own corners, a header that moves it, edges that resize it and the NDL window
//! controls where the desktop keeps them.

use eframe::egui::{self, pos2, vec2, CornerRadius, Rect, Stroke, StrokeKind, Ui, UiBuilder};
use nodalia_theme::enterprise::chrome;
use nodalia_theme::window_controls::Labels;
use nodalix_base::translate;

use crate::theme::Look;

/// The header's height.
pub const HEADER: f32 = 52.0;
/// The gap around and between the parts of the window.
pub const GAP: f32 = 8.0;
/// The window's corners.
const CORNER: u8 = 14;

const ES: &[(&str, &str)] = &[
    ("Minimize", "Minimizar"),
    ("Maximize", "Maximizar"),
    ("Restore", "Restaurar"),
];

/// Paints the window and says where the header and the content go.
pub fn frame(ui: &mut Ui, look: &Look) -> (Rect, Rect) {
    let full = ui.ctx().content_rect();
    let still = ui.input(|i| {
        i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false)
    });
    let corner = CornerRadius::same(if still { 0 } else { CORNER });
    let painter = ui.painter();
    painter.rect_filled(full, corner, look.color(look.palette.surface_window));
    if !still {
        painter.rect_stroke(
            full,
            corner,
            Stroke::new(
                1.0,
                look.color(look.palette.border_default).gamma_multiply(0.6),
            ),
            StrokeKind::Inside,
        );
    }
    let header = Rect::from_min_size(full.min, vec2(full.width(), HEADER));
    let content = Rect::from_min_max(
        pos2(full.left() + GAP, header.bottom()),
        pos2(full.right() - GAP, full.bottom() - GAP),
    );
    chrome::drag_area(ui, header);
    (header, content)
}

/// Call last, over everything: the edges that resize.
pub fn edges(ui: &Ui) {
    chrome::resize_edges(ui, ui.ctx().content_rect());
}

/// Draws the header: `start` from the left, `end` from the right before the window controls, and
/// the title with its subtitle in the middle of the window.
pub fn header(
    ui: &mut Ui,
    look: &Look,
    row: Rect,
    title: &str,
    subtitle: &str,
    start: impl FnOnce(&mut Ui),
    end: impl FnOnce(&mut Ui),
) {
    let inner = row.shrink2(vec2(10.0, 8.0));
    let side = chrome::side();
    let controls = chrome::CONTROLS_WIDTH + 6.0;
    let (left, right) = match side {
        nodalia_theme::titlebar::Side::Left => (controls, 0.0),
        nodalia_theme::titlebar::Side::Right => (0.0, controls),
    };
    let labels = Labels {
        minimize: translate("Minimize", ES),
        maximize: translate("Maximize", ES),
        restore: translate("Restore", ES),
        close: translate("Close", ES),
    };
    chrome::controls(ui, inner, &look.palette, look.mode, labels);

    let start_rect = Rect::from_min_max(inner.min + vec2(left, 0.0), inner.max - vec2(right, 0.0));
    let mut leading = ui.new_child(
        UiBuilder::new()
            .id_salt("header-start")
            .max_rect(start_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    start(&mut leading);
    let start_end = leading.min_rect().right();
    let mut trailing = ui.new_child(
        UiBuilder::new()
            .id_salt("header-end")
            .max_rect(start_rect)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    end(&mut trailing);
    let end_start = trailing.min_rect().left();

    // The title sits in the middle of the window. Where the buttons leave too little room
    // there, it moves to the free side, and narrows only when that is not enough either.
    let free = egui::Rangef::new(start_end + 12.0, (end_start - 12.0).max(start_end + 12.0));
    let painter = ui
        .painter()
        .with_clip_rect(Rect::from_x_y_ranges(free, inner.y_range()));
    let line = |text: &str, font, ink| {
        let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, ink);
        job.wrap = egui::text::TextWrapping::truncate_at_width(free.span());
        painter.layout_job(job)
    };
    let heading = line(title, look.strong(14.0), look.ink());
    let under = (!subtitle.is_empty()).then(|| line(subtitle, look.regular(11.5), look.quiet()));
    let widest = under
        .as_ref()
        .map_or(0.0, |u| u.size().x)
        .max(heading.size().x);
    let middle = row
        .center()
        .x
        .max(free.min + widest / 2.0)
        .min(free.max - widest / 2.0);
    let x = |w: f32| middle - w / 2.0;
    let height = heading.size().y + under.as_ref().map_or(0.0, |u| u.size().y);
    let top = row.center().y - height / 2.0;
    let second = top + heading.size().y;
    painter.galley(pos2(x(heading.size().x), top), heading, look.ink());
    if let Some(under) = under {
        painter.galley(pos2(x(under.size().x), second), under, look.quiet());
    }
}

/// An island: a panel surface with round corners on the window.
pub fn island(ui: &Ui, look: &Look, rect: Rect) {
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(12),
        look.color(look.palette.surface_panel),
    );
}
