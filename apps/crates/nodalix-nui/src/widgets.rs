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

const TAB_GAP: f32 = 4.0;
// Leading inset, then a gap and a separate hit target for the close button.
const TAB_CHROME: f32 = 10.0 + 4.0 + 26.0;
const TAB_MIN: f32 = TAB_CHROME + 32.0;
const ACTIVE_MIN: f32 = TAB_CHROME + 96.0;

/// Keep short titles at their natural width. Give the active tab first choice
/// of the remaining space, then shrink the others in proportion to their spare
/// width. Below the readable minimum the strip scrolls instead.
fn fit_tabs(widths: &mut [f32], active: usize, available: f32) {
    let Some(&chosen) = widths.get(active) else {
        return;
    };
    let room = available - TAB_GAP * (widths.len() - 1) as f32;
    let mut minimum = 0.0;
    let mut spare = 0.0;
    for (at, &width) in widths.iter().enumerate() {
        if at != active {
            minimum += width.min(TAB_MIN);
            spare += (width - TAB_MIN).max(0.0);
        }
    }
    let selected = chosen.min((room - minimum).max(ACTIVE_MIN)).min(available);
    widths[active] = selected;
    if spare > 0.0 {
        let fraction = ((room - selected - minimum) / spare).clamp(0.0, 1.0);
        for (at, width) in widths.iter_mut().enumerate() {
            if at != active && *width > TAB_MIN {
                *width = TAB_MIN + ((*width - TAB_MIN) * fraction).floor();
            }
        }
    }
}

#[derive(Clone, Copy)]
struct TabView {
    active: usize,
    count: usize,
    width: f32,
    offset: f32,
    visible: bool,
}

fn tab_left(widths: &[f32], active: usize) -> f32 {
    widths[..active].iter().sum::<f32>() + TAB_GAP * active as f32
}

/// Reveal just the missing portion on a selection or layout change. Leaving
/// the offset unset between changes preserves the wheel and its momentum.
fn reveal_tab(previous: Option<TabView>, widths: &[f32], active: usize, width: f32) -> Option<f32> {
    let chosen = *widths.get(active)?;
    let left = tab_left(widths, active);
    // A shell may supply its title after the tab first appears. Keep a
    // visible tab in view as it grows, but let the user scroll away.
    if previous.is_some_and(|p| {
        p.active == active
            && p.count == widths.len()
            && p.width == width
            && (!p.visible || (p.offset <= left && p.offset + width >= left + chosen))
    }) {
        return None;
    }
    let total = widths.iter().sum::<f32>() + TAB_GAP * (widths.len() - 1) as f32;
    let offset = previous.map_or(0.0, |p| p.offset);
    Some(
        offset
            .max(left + chosen - width)
            .min(left)
            .min((total - width).max(0.0)),
    )
}

fn tab_label(ui: &Ui, look: &Look, name: &str, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job =
        egui::text::LayoutJob::simple_singleline(name.to_owned(), look.medium(12.5), look.ink());
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    ui.painter().layout_job(job)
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
    let area = area.intersect(ui.clip_rect());
    if names.is_empty() || area.width() < 32.0 || area.height() < 20.0 {
        return pressed;
    }
    let width = area.width().floor();
    let (labels, mut widths): (Vec<_>, Vec<_>) = names
        .iter()
        .map(|name| {
            let label = tab_label(ui, look, name, 180.0);
            let natural = label.size().x.ceil() + TAB_CHROME;
            (label, natural)
        })
        .unzip();
    fit_tabs(&mut widths, active, width);
    let mut strip = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("tabs")
            .max_rect(area)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    strip.shrink_clip_rect(area);
    // The wheel moves the strip sideways.
    strip.style_mut().always_scroll_the_only_direction = true;
    let view = strip.scope_id().with("last tab view");
    let previous = strip.data(|data| data.get_temp::<TabView>(view));
    let mut scroll = egui::ScrollArea::horizontal()
        .id_salt("tab scroll")
        .min_scrolled_width(0.0)
        .content_margin(egui::Margin::ZERO);
    if let Some(offset) = reveal_tab(previous, &widths, active, width) {
        scroll = scroll.horizontal_scroll_offset(offset);
    }
    let output = scroll.show(&mut strip, |ui| {
        ui.spacing_mut().item_spacing.x = TAB_GAP;
        for (at, (name, mut galley)) in names.iter().zip(labels).enumerate() {
            let size = vec2(widths[at], (area.height() - 6.0).max(20.0));
            let (id, rect) = ui.allocate_space(size);
            let (title, hit) = rect.split_left_right_at_x(rect.right() - 26.0);
            let response = ui.interact(title, id, Sense::click());
            let button = ui.interact(hit, id.with("close"), Sense::click());
            let selected = at == active;
            response.widget_info(|| {
                WidgetInfo::selected(Role::Button, ui.is_enabled(), selected, name.as_str())
            });
            button.widget_info(|| {
                WidgetInfo::labeled(Role::Button, ui.is_enabled(), format!("{close} {name}"))
            });
            if response.clicked() {
                pressed.show = Some(at);
            }
            if response.middle_clicked() || button.clicked() || button.middle_clicked() {
                pressed.close = Some(at);
            }
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let hover = ui
                .ctx()
                .animate_bool_responsive(id, response.hovered() || button.hovered());
            let fill = if selected {
                look.color(look.palette.surface_panel)
            } else {
                row_fill(look, hover, false)
            };
            ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
            let room = (rect.width() - TAB_CHROME).max(0.0);
            if room > 0.0 && galley.size().x > room {
                galley = tab_label(ui, look, name, room);
            }
            if galley.elided || galley.size().x > room {
                response.on_hover_text(name);
            }
            if room > 0.0 {
                let top = rect.center().y - galley.size().y / 2.0;
                ui.painter().with_clip_rect(title).galley(
                    pos2(rect.left() + 10.0, top),
                    galley,
                    look.ink(),
                );
            }
            let cross = Rect::from_center_size(
                pos2(rect.right() - 15.0, rect.center().y),
                vec2(20.0, 20.0),
            );
            if button.hovered() {
                ui.painter()
                    .rect_filled(cross, CornerRadius::same(10), row_fill(look, 1.0, false));
            }
            icon(ui, cross.shrink(5.0), "close", look.quiet());
        }
    });
    let offset = output.state.clamped_offset().x;
    let visible = widths.get(active).is_some_and(|&chosen| {
        let left = tab_left(&widths, active);
        offset <= left && offset + width >= left + chosen
    });
    strip.data_mut(|data| {
        data.insert_temp(
            view,
            TabView {
                active,
                count: names.len(),
                width,
                offset,
                visible,
            },
        )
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

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton};

    #[test]
    fn narrow_strips_protect_short_names_and_the_selected_title() {
        let natural = [54.0, 220.0, 210.0, 150.0];
        let mut widths = natural;
        fit_tabs(&mut widths, 2, 700.0);
        assert_eq!(widths, natural);
        fit_tabs(&mut widths, 2, 480.0);
        assert_eq!((widths[0], widths[2]), (54.0, 210.0));
        assert!(widths[1] > widths[3] && widths[3] >= TAB_MIN);
        assert!(widths.iter().sum::<f32>() + 3.0 * TAB_GAP <= 480.0);
        fit_tabs(&mut widths, 2, 240.0);
        assert_eq!(widths, [54.0, TAB_MIN, ACTIVE_MIN, TAB_MIN]);
        fit_tabs(&mut widths, 2, 90.0);
        assert_eq!(widths[2], 90.0);
    }

    #[test]
    fn reveal_moves_only_as_far_as_needed_and_never_undoes_manual_scrolling() {
        let widths = [80.0; 6];
        let view = TabView {
            active: 3,
            count: 6,
            width: 200.0,
            offset: 100.0,
            visible: false,
        };
        assert_eq!(reveal_tab(Some(view), &widths, 3, 200.0), None);
        assert_eq!(reveal_tab(Some(view), &widths, 2, 200.0), Some(100.0));
        assert_eq!(reveal_tab(Some(view), &widths, 3, 120.0), Some(212.0));
        assert_eq!(reveal_tab(Some(view), &widths, 0, 200.0), Some(0.0));
        assert_eq!(reveal_tab(Some(view), &widths[..4], 3, 200.0), Some(132.0));
        assert_eq!(reveal_tab(Some(view), &[], 0, 200.0), None);
    }

    #[test]
    fn a_late_terminal_title_only_follows_a_tab_still_in_view() {
        let view = TabView {
            active: 2,
            count: 3,
            width: 200.0,
            offset: 28.0,
            visible: true,
        };
        assert_eq!(reveal_tab(Some(view), &[80.0, 80.0, 60.0], 2, 200.0), None);
        let longer = [80.0, 80.0, 120.0];
        assert_eq!(reveal_tab(Some(view), &longer, 2, 200.0), Some(88.0));
        let scrolled = TabView {
            visible: false,
            offset: 0.0,
            ..view
        };
        assert_eq!(reveal_tab(Some(scrolled), &longer, 2, 200.0), None);
    }

    #[test]
    fn the_active_tab_and_its_close_button_survive_resize_and_wheel_input() {
        let ctx = egui::Context::default();
        let shell = crate::Shell::detached(ctx.clone());
        let names: Vec<_> = (0..10)
            .map(|i| format!("{i} — {}", "proyecto ".repeat(10)))
            .collect();
        let frame = |width, active: usize, events| {
            let area = Rect::from_min_size(pos2(20.0, 10.0), vec2(width, 36.0));
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(600.0, 100.0))),
                events,
                ..Default::default()
            };
            let mut action = TabsPressed::default();
            let mut output = ctx.run_ui(input, |ui| {
                action = tabs(ui, &shell.look, area, &names, active, "Close");
            });
            output.textures_delta.clear();
            let title = output.shapes.iter().find_map(|part| match &part.shape {
                egui::Shape::Text(text) if text.galley.text() == names[active] => {
                    assert!(text.galley.elided);
                    assert!(part.clip_rect.left() >= area.left());
                    assert!(part.clip_rect.right() <= area.right());
                    Some(text.pos.x)
                }
                _ => None,
            });
            (action, title)
        };
        assert!(frame(400.0, 0, vec![]).1.is_some());
        assert!(frame(400.0, 9, vec![]).1.is_some());
        let x = frame(120.0, 9, vec![]).1.unwrap();
        assert!((x - 30.0).abs() <= 1.0);
        let point = pos2(125.0, 28.0);
        let click = |pressed| Event::PointerButton {
            pos: point,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(120.0, 9, vec![Event::PointerMoved(point), click(true)]);
        let (pressed, _) = frame(120.0, 9, vec![click(false)]);
        assert_eq!(pressed.close, Some(9));
        assert_eq!(pressed.show, None);

        frame(
            120.0,
            9,
            vec![Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: vec2(0.0, 3.0),
                modifiers: Modifiers::NONE,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
            }],
        );
        for _ in 0..15 {
            frame(120.0, 9, vec![]);
        }
        assert!(frame(120.0, 9, vec![]).1.is_none_or(|left| left > x + 5.0));
        assert!(frame(120.0, 0, vec![]).1.is_some());
    }
}
