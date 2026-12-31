//! The small parts every screen uses: buttons that are only a picture, rows, menus and the
//! empty state.

use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, Rect, Response, Role, Sense, Ui, WidgetInfo,
};
use nodalia_theme::icons;

use crate::theme::{focus_ring, row_fill, Look};

/// Paints the NDL icon `name` in `rect`: its suite drawing in `ink`, with the node in the accent.
/// In any other colour (a warning, a chosen row) it is all that colour.
pub fn icon(ui: &Ui, rect: Rect, name: &str, ink: Color32) {
    if let Some(found) = icons::get(name) {
        let accent = ui.visuals().selection.stroke.color;
        icons::suite::paint_tool(ui.painter(), rect, found, ink, accent);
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

/// The field a list is searched with: a magnifier and what is typed. `name` is what it is called
/// for those who cannot see it, `hint` what it shows while empty.
pub fn search_field(
    ui: &mut Ui,
    look: &Look,
    id: egui::Id,
    query: &mut String,
    hint: &str,
    name: &str,
) -> Response {
    let response = nodalia_theme::creator::field_frame(&look.shared())
        .inner_margin(egui::Margin::symmetric(9, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (glyph, _) = ui.allocate_exact_size(vec2(14.0, 18.0), Sense::hover());
                let glyph = Rect::from_center_size(glyph.center(), vec2(14.0, 14.0));
                icon(ui, glyph, "search", look.quiet());
                ui.add(
                    egui::TextEdit::singleline(query)
                        .id(id)
                        .frame(egui::Frame::NONE)
                        .margin(egui::Margin::ZERO)
                        .min_size(vec2(0.0, 18.0))
                        .align(Align2::LEFT_CENTER)
                        .hint_text(hint)
                        .desired_width(f32::INFINITY),
                )
            })
            .inner
        })
        .inner;
    ui.ctx()
        .accesskit_node_builder(id, |node| node.set_label(name));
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

/// What was done to a strip of [`tabs`].
#[derive(Debug, Default)]
pub struct TabsPressed {
    pub show: Option<usize>,
    pub close: Option<usize>,
}

/// A strip of tabs across `area`: the active one raised, each with a button that closes it (as a
/// middle click does). `close` says what that button does, for those who cannot see it.
pub fn tabs(
    ui: &mut Ui,
    look: &Look,
    area: Rect,
    names: &[String],
    active: usize,
    close: &str,
) -> TabsPressed {
    let mut pressed = TabsPressed::default();
    let mut strip = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("tabs")
            .max_rect(area)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    // The wheel moves the strip sideways.
    strip.style_mut().always_scroll_the_only_direction = true;
    egui::ScrollArea::horizontal()
        .id_salt("tab scroll")
        .show(&mut strip, |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (at, name) in names.iter().enumerate() {
                let mut job = egui::text::LayoutJob::simple_singleline(
                    name.clone(),
                    look.medium(12.5),
                    look.ink(),
                );
                job.wrap = egui::text::TextWrapping::truncate_at_width(180.0);
                let galley = ui.painter().layout_job(job);
                let size = vec2(galley.size().x + 40.0, area.height() - 6.0);
                let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                let selected = at == active;
                response.widget_info(|| {
                    WidgetInfo::selected(Role::Button, true, selected, name.as_str())
                });
                let hover = ui
                    .ctx()
                    .animate_bool_responsive(response.id, response.hovered());
                let fill = if selected {
                    look.color(look.palette.surface_panel)
                } else {
                    row_fill(look, hover, false)
                };
                ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
                let top = rect.center().y - galley.size().y / 2.0;
                ui.painter()
                    .galley(pos2(rect.left() + 10.0, top), galley, look.ink());
                if response.clicked() {
                    pressed.show = Some(at);
                }
                if response.middle_clicked() {
                    pressed.close = Some(at);
                }
                let cross = Rect::from_center_size(
                    pos2(rect.right() - 15.0, rect.center().y),
                    vec2(20.0, 20.0),
                );
                let button = ui.interact(cross, response.id.with("close"), Sense::click());
                let label = format!("{close} {name}");
                button.widget_info(|| WidgetInfo::labeled(Role::Button, true, label.as_str()));
                if button.hovered() {
                    ui.painter().rect_filled(
                        cross,
                        CornerRadius::same(10),
                        row_fill(look, 1.0, false),
                    );
                }
                icon(ui, cross.shrink(5.0), "close", look.quiet());
                if button.clicked() {
                    pressed.close = Some(at);
                }
            }
        });
    pressed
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
    // It is only painted, so a screen reader is told what it says.
    ui.interact(rect, ui.scope_id().with("empty"), Sense::hover())
        .widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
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

/// A switch: on to the right, filled with the accent.
pub fn switch(ui: &mut Ui, look: &Look, on: &mut bool, label: &str) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(vec2(38.0, 22.0), Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::selected(Role::Switch, enabled, *on, label));
    let slide = ui.ctx().animate_bool_responsive(response.id, *on);
    let off = look.color(look.palette.control_bg_pressed);
    let accent = look.color(look.palette.accent_default);
    let fill = off.lerp_to_gamma(accent, slide);
    ui.painter().rect_filled(rect, CornerRadius::same(11), fill);
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(11),
            focus_ring(look),
            egui::StrokeKind::Outside,
        );
    }
    let at = pos2(
        rect.left() + 11.0 + slide * (rect.width() - 22.0),
        rect.center().y,
    );
    ui.painter().circle_filled(at, 9.0, Color32::WHITE);
    response
}

/// `#rrggbb` as a colour; grey for anything else.
pub fn hex(text: &str) -> Color32 {
    Color32::from_hex(text).unwrap_or(Color32::GRAY)
}

/// A row of colours to choose from. `true` when another was chosen.
pub fn swatches(ui: &mut Ui, look: &Look, colors: &[&str], chosen: &mut String) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for color in colors {
            let (rect, response) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
            let selected = chosen == color;
            response
                .widget_info(|| WidgetInfo::selected(Role::RadioButton, true, selected, *color));
            ui.painter().circle_filled(rect.center(), 9.0, hex(color));
            if selected || response.has_focus() {
                let ring = egui::Stroke::new(2.0, look.color(look.palette.border_focus));
                ui.painter().circle_stroke(rect.center(), 13.0, ring);
            }
            if response.clicked() && !selected {
                *chosen = (*color).to_string();
                changed = true;
            }
        }
    });
    changed
}

/// Choices side by side in one track, the chosen one raised. `true` when another was chosen.
pub fn segmented(
    ui: &mut Ui,
    look: &Look,
    size: egui::Vec2,
    names: &[&str],
    chosen: &mut usize,
) -> bool {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(
        rect,
        CornerRadius::same(10),
        look.color(look.palette.surface_sunken),
    );
    let each = size.x / names.len().max(1) as f32;
    let id = ui.scope_id().with(("segmented", names.first().copied()));
    let at = ui.ctx().animate_value_with_time(id, *chosen as f32, 0.14);
    let raised = Rect::from_min_size(rect.min + vec2(at * each, 0.0), vec2(each, rect.height()));
    ui.painter().rect_filled(
        raised.shrink(3.0),
        CornerRadius::same(8),
        look.color(look.palette.surface_overlay),
    );
    let enabled = ui.is_enabled();
    let mut changed = false;
    for (index, name) in names.iter().enumerate() {
        let cell = Rect::from_min_size(
            pos2(rect.left() + each * index as f32, rect.top()),
            vec2(each, rect.height()),
        );
        let response = ui.interact(cell, id.with(index), Sense::click());
        let on = *chosen == index;
        response.widget_info(|| WidgetInfo::selected(Role::RadioButton, enabled, on, *name));
        if response.has_focus() {
            ui.painter().rect_stroke(
                cell.shrink(3.0),
                CornerRadius::same(8),
                focus_ring(look),
                egui::StrokeKind::Inside,
            );
        }
        ui.painter().text(
            cell.center(),
            Align2::CENTER_CENTER,
            name,
            look.medium(12.5),
            if on { look.ink() } else { look.quiet() },
        );
        if response.clicked() && enabled && !on {
            *chosen = index;
            changed = true;
        }
    }
    changed
}
