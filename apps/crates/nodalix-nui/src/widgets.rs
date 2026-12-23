//! The small parts every screen uses: buttons that are only a picture, rows, menus and the
//! empty state.

use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, Rect, Response, Role, Sense, Ui, WidgetInfo,
};
use nodalia_theme::icons;

use crate::theme::{focus_ring, row_fill, Look};

/// Paints the NDL icon `name` in `rect`.
pub fn icon(ui: &Ui, rect: Rect, name: &str, ink: Color32) {
    if let Some(found) = icons::get(name) {
        icons::paint(ui.painter(), rect, found, icons::Style::regular(ink));
    }
}

/// A button that only shows a picture, named for those who cannot see it.
pub fn icon_button(ui: &mut Ui, look: &Look, name: &str, label: &str) -> Response {
    let enabled = ui.is_enabled();
    let (rect, response) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
    let hover = ui
        .ctx()
        .animate_bool_responsive(response.id, response.hovered() && enabled);
    let pressed = response.is_pointer_button_down_on();
    let fill = if pressed {
        look.color(look.palette.control_bg_pressed)
    } else {
        look.color(look.palette.control_bg_hover)
            .gamma_multiply(hover)
    };
    ui.painter().rect_filled(rect, CornerRadius::same(9), fill);
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(9),
            focus_ring(look),
            egui::StrokeKind::Inside,
        );
    }
    let ink = if enabled {
        look.ink()
    } else {
        look.color(look.palette.text_disabled)
    };
    let glyph = Rect::from_center_size(rect.center(), vec2(18.0, 18.0));
    icon(ui, glyph, name, ink);
    response.on_hover_text(label)
}

/// A row of a sidebar or a menu: an icon, a label and, at the right, a quiet note.
pub fn row(
    ui: &mut Ui,
    look: &Look,
    name: &str,
    label: &str,
    note: &str,
    selected: bool,
) -> Response {
    let height = look.size(32.0);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::selected(Role::Button, enabled, selected, label));
    let hover = ui
        .ctx()
        .animate_bool_responsive(response.id, response.hovered() || response.has_focus());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(8), row_fill(look, hover, selected));
    let glyph = Rect::from_center_size(pos2(rect.left() + 17.0, rect.center().y), vec2(16.0, 16.0));
    icon(
        ui,
        glyph,
        name,
        if selected { look.ink() } else { look.quiet() },
    );
    let note_galley = (!note.is_empty()).then(|| {
        ui.painter()
            .layout_no_wrap(note.to_owned(), look.regular(11.5), look.faint())
    });
    let taken = note_galley.as_ref().map_or(0.0, |g| g.size().x + 8.0);
    let mut job = egui::text::LayoutJob::simple_singleline(
        label.to_owned(),
        if selected {
            look.medium(13.5)
        } else {
            look.regular(13.5)
        },
        look.ink(),
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width((rect.width() - 40.0 - taken).max(20.0));
    let text = ui.painter().layout_job(job);
    ui.painter().galley(
        pos2(rect.left() + 32.0, rect.center().y - text.size().y / 2.0),
        text,
        look.ink(),
    );
    if let Some(note) = note_galley {
        let at = Align2::RIGHT_CENTER
            .anchor_size(pos2(rect.right() - 10.0, rect.center().y), note.size());
        ui.painter().galley(at.min, note, look.faint());
    }
    response
}

/// One line of a menu: icon, label, shortcut and what choosing it does.
pub struct MenuLine<'a, T> {
    pub icon: &'a str,
    pub label: &'a str,
    pub shortcut: String,
    pub action: T,
}

/// A button that opens a menu, one block per section. Returns what was chosen.
pub fn menu_button<T: Copy>(
    ui: &mut Ui,
    look: &Look,
    name: &str,
    label: &str,
    sections: &[Vec<MenuLine<'_, T>>],
) -> Option<T> {
    let button = icon_button(ui, look, name, label);
    let mut chosen = None;
    egui::Popup::menu(&button).gap(4.0).show(|ui| {
        ui.set_width(look.size(250.0));
        ui.spacing_mut().item_spacing.y = 2.0;
        for (at, section) in sections.iter().enumerate() {
            if at > 0 {
                ui.separator();
            }
            for line in section {
                if row(ui, look, line.icon, line.label, &line.shortcut, false).clicked() {
                    chosen = Some(line.action);
                    ui.close();
                }
            }
        }
    });
    chosen
}

/// The middle of an empty pane: an icon and a line under it.
pub fn empty(ui: &Ui, look: &Look, rect: Rect, name: &str, text: &str) {
    let glyph = Rect::from_center_size(rect.center() - vec2(0.0, 26.0), vec2(44.0, 44.0));
    icon(ui, glyph, name, look.faint().gamma_multiply(0.7));
    let galley = ui.painter().layout(
        text.to_owned(),
        look.regular(14.0),
        look.quiet(),
        (rect.width() - 48.0).max(80.0),
    );
    let at = pos2(
        rect.center().x - galley.size().x / 2.0,
        rect.center().y + 8.0,
    );
    ui.painter().galley(at, galley, look.quiet());
}

/// How long a toast stays.
pub const TOAST: f64 = 1.8;

/// A short line at the foot of the window that says something was done and goes away. `since` is
/// when it was said, in the clock of the input.
pub fn toast(ctx: &egui::Context, look: &Look, text: &str, since: f64) {
    let age = ctx.input(|i| i.time) - since;
    if !(0.0..TOAST).contains(&age) {
        return;
    }
    let appear = ctx.animate_bool_responsive(egui::Id::unique(("toast", since.to_bits())), true);
    let leaving = ((TOAST - age) / 0.25).clamp(0.0, 1.0) as f32;
    egui::Area::new(egui::Id::unique("toast"))
        .order(egui::Order::Tooltip)
        .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -20.0 - 6.0 * appear))
        .interactable(false)
        .show(ctx, |ui| {
            ui.set_opacity(appear.min(leaving));
            egui::Frame::NONE
                .fill(look.color(look.palette.surface_inverse))
                .corner_radius(CornerRadius::same(18))
                .inner_margin(egui::Margin::symmetric(16, 8))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(text)
                            .font(look.medium(13.0))
                            .color(look.color(look.palette.surface_panel)),
                    );
                });
        });
    ctx.request_repaint();
}
