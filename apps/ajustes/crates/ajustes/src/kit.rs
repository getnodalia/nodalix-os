//! The pieces a page of Settings is made of: groups of rows on an island, and the controls a row
//! ends with.

use nodalix_nui::theme::{focus_ring, row_fill, Look};
use nodalix_nui::ui::{
    self, vec2, Align, Color32, CornerRadius, Id, Layout, Rect, Response, Sense, Stroke, Ui,
    UiBuilder, WidgetInfo,
};
use nodalix_nui::widgets;

use crate::i18n::tr;

/// The widest a page gets.
pub(crate) const COLUMN: f32 = 720.0;
/// The inside margin of a row.
const SIDE: f32 = 14.0;

/// A scrolled page, its content centred and no wider than reads well.
pub fn page(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui)) {
    ui::ScrollArea::vertical()
        .id_salt(id)
        .auto_shrink(false)
        .show(ui, |ui| {
            let width = (ui.available_width() - 16.0).min(COLUMN);
            let left = ((ui.available_width() - width) / 2.0).max(0.0);
            let area = Rect::from_min_size(
                ui.cursor().min + vec2(left, 4.0),
                vec2(width, f32::INFINITY),
            );
            let mut column = ui.new_child(
                UiBuilder::new()
                    .max_rect(area)
                    .layout(Layout::top_down(Align::Min)),
            );
            column.spacing_mut().item_spacing.y = 18.0;
            add(&mut column);
            column.add_space(6.0);
            let used = column.min_rect();
            ui.allocate_rect(used, Sense::hover());
        });
}

pub fn title(ui: &mut Ui, look: &Look, text: &str) {
    ui.label(
        ui::RichText::new(text)
            .font(look.strong(14.0))
            .color(look.ink()),
    );
}

pub fn quiet(ui: &mut Ui, look: &Look, text: &str) {
    ui.add(
        ui::Label::new(
            ui::RichText::new(text)
                .font(look.regular(12.5))
                .color(look.quiet()),
        )
        .wrap(),
    );
}

/// The rows of one card, drawn one under the other with a line between them.
pub struct Rows<'a> {
    ui: &'a mut Ui,
    look: &'a Look,
    count: usize,
}

impl<'a> Rows<'a> {
    /// Room for the next row, after the line that parts it from the one before.
    pub fn next(&mut self) -> &mut Ui {
        if self.count > 0 {
            let (line, _) = self
                .ui
                .allocate_exact_size(vec2(self.ui.available_width(), 1.0), Sense::hover());
            self.ui.painter().hline(
                line.x_range().shrink(SIDE),
                line.center().y,
                Stroke::new(1.0, self.look.color(self.look.palette.border_subtle)),
            );
        }
        self.count += 1;
        self.ui
    }

    /// A row: its icon (none when empty), title and subtitle, then what `end` puts at the right.
    pub fn row(&mut self, icon: &str, title: &str, subtitle: &str, end: impl FnOnce(&mut Ui)) {
        let look = self.look;
        row(self.next(), look, icon, title, subtitle, end);
    }

    /// A row whose picture is drawn by `art`.
    pub fn row_art(
        &mut self,
        art: impl FnOnce(&mut Ui, Rect),
        title: &str,
        subtitle: &str,
        end: impl FnOnce(&mut Ui),
    ) {
        let look = self.look;
        row_art(
            self.next(),
            look,
            (PICTURE, Some(Box::new(art))),
            title,
            subtitle,
            end,
        );
    }

    /// A row that goes somewhere or does something when pressed.
    pub fn link(&mut self, icon: &str, title: &str, subtitle: &str) -> Response {
        let look = self.look;
        let art = move |ui: &mut Ui, rect: Rect| widgets::icon(ui, rect, icon, look.quiet());
        let art: Option<Art<'_>> = (!icon.is_empty()).then(|| Box::new(art) as Art<'_>);
        self.pressable(18.0, art, title, subtitle)
    }

    /// [`Rows::link`] with the picture drawn by `art`.
    pub fn link_art(
        &mut self,
        art: impl FnOnce(&mut Ui, Rect),
        title: &str,
        subtitle: &str,
    ) -> Response {
        self.pressable(PICTURE, Some(Box::new(art)), title, subtitle)
    }

    fn pressable(
        &mut self,
        side: f32,
        art: Option<Art<'_>>,
        title: &str,
        subtitle: &str,
    ) -> Response {
        let look = self.look;
        let ui = self.next();
        let mut chevron = None;
        let used = ui.scope_builder(UiBuilder::new().sense(Sense::click()), |ui| {
            let hovered = ui.response().hovered();
            let back = ui.painter().add(ui::Shape::Noop);
            row_art(ui, look, (side, art), title, subtitle, |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                chevron = Some(rect);
            });
            (hovered, back)
        });
        let (hovered, back) = used.inner;
        let response = used.response;
        if hovered || response.has_focus() {
            ui.painter().set(
                back,
                ui::Shape::rect_filled(
                    response.rect,
                    CornerRadius::same(10),
                    row_fill(look, 1.0, false),
                ),
            );
        }
        if let Some(rect) = chevron {
            widgets::icon(ui, rect, "chevron-right", look.quiet());
        }
        let name = if subtitle.is_empty() {
            title.to_string()
        } else {
            format!("{title}, {subtitle}")
        };
        response.widget_info(|| WidgetInfo::labeled(ui::Role::Button, true, name.as_str()));
        response
    }

    pub fn look(&self) -> &'a Look {
        self.look
    }
}

/// One row of a card.
pub fn row(
    ui: &mut Ui,
    look: &Look,
    icon: &str,
    title: &str,
    subtitle: &str,
    end: impl FnOnce(&mut Ui),
) {
    // A name the set does not have would draw nothing at all.
    debug_assert!(
        icon.is_empty() || nodalix_nui::ndl::icons::get(icon).is_some(),
        "{icon}"
    );
    let art = |ui: &mut Ui, rect: Rect| widgets::icon(ui, rect, icon, look.quiet());
    let art: Option<Art<'_>> = if icon.is_empty() {
        None
    } else {
        Some(Box::new(art))
    };
    row_art(ui, look, (18.0, art), title, subtitle, end);
}

/// What draws the picture at the start of a row.
pub type Art<'a> = Box<dyn FnOnce(&mut Ui, Rect) + 'a>;

/// The side of the picture of an application, an account or a thing on the disk.
const PICTURE: f32 = 26.0;

fn row_art(
    ui: &mut Ui,
    look: &Look,
    (side, art): (f32, Option<Art<'_>>),
    title: &str,
    subtitle: &str,
    end: impl FnOnce(&mut Ui),
) {
    let full = ui.available_width();
    let least = look.size(if subtitle.is_empty() { 46.0 } else { 56.0 });
    ui.allocate_ui_with_layout(
        vec2(full, least),
        Layout::right_to_left(Align::Center),
        |ui| {
            ui.set_width(full);
            ui.set_min_height(least);
            ui.add_space(SIDE);
            ui.spacing_mut().item_spacing.x = 8.0;
            end(ui);
            ui.add_space(4.0);
            // What is left, from the left edge, is for the words.
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add_space(SIDE);
                if let Some(art) = art {
                    let (rect, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
                    art(ui, rect);
                    ui.add_space(4.0);
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    // Centre the one or two lines in the row.
                    let lines = look.size(if subtitle.is_empty() { 18.0 } else { 36.0 });
                    ui.add_space(((least - lines) / 2.0 - 2.0).max(4.0));
                    ui.add(
                        ui::Label::new(ui::RichText::new(title).font(look.regular(13.5)).color(
                            if ui.is_enabled() {
                                look.ink()
                            } else {
                                look.faint()
                            },
                        ))
                        .wrap(),
                    );
                    if !subtitle.is_empty() {
                        ui.add(
                            ui::Label::new(
                                ui::RichText::new(subtitle)
                                    .font(look.regular(12.0))
                                    .color(look.quiet()),
                            )
                            .wrap(),
                        );
                    }
                    ui.add_space(6.0);
                });
            });
        },
    );
}

/// A card of rows, with a title and a line under it when they are not empty.
pub fn group(
    ui: &mut Ui,
    look: &Look,
    heading: &str,
    description: &str,
    add: impl FnOnce(&mut Rows<'_>),
) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        if !heading.is_empty() {
            title(ui, look, heading);
        }
        if !description.is_empty() {
            quiet(ui, look, description);
        }
        ui::Frame::NONE
            .fill(look.color(look.palette.surface_panel))
            .corner_radius(CornerRadius::same(16))
            .shadow(ui::epaint::Shadow {
                offset: [0, 2],
                blur: 10,
                spread: 0,
                color: ui.visuals().popup_shadow.color.gamma_multiply(0.40),
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 0.0;
                add(&mut Rows { ui, look, count: 0 });
            });
    });
}

/// The controls inside a row are spaced normally again.
fn spaced<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        add(ui)
    })
    .inner
}

/// A switch; returns the new state when it was pressed.
pub fn switch(ui: &mut Ui, look: &Look, on: bool, label: &str) -> Option<bool> {
    let mut value = on;
    widgets::switch(ui, look, &mut value, label)
        .changed()
        .then_some(value)
}

/// A row with a switch. Returns the new state when it was pressed.
pub fn switch_row(
    rows: &mut Rows<'_>,
    icon: &str,
    title: &str,
    subtitle: &str,
    on: bool,
    enabled: bool,
) -> Option<bool> {
    let look = rows.look;
    let mut changed = None;
    rows.row(icon, title, subtitle, |ui| {
        ui.add_enabled_ui(enabled, |ui| {
            changed = switch(ui, look, on, title);
        });
    });
    changed
}

/// A list to choose one of `items` from. Returns what was picked.
pub fn pick(
    ui: &mut Ui,
    look: &Look,
    id: &str,
    label: &str,
    items: &[&str],
    selected: Option<usize>,
    width: f32,
) -> Option<usize> {
    let current = selected.and_then(|i| items.get(i)).copied().unwrap_or("");
    let width = width.min(ui.available_width() - 24.0).max(120.0);
    let picked = spaced(ui, |ui| {
        ui.push_id(id, |ui| {
            nodalix_nui::ndl::creator::picker(
                ui,
                &look.shared(),
                id,
                current,
                items,
                selected,
                width,
            )
        })
        .inner
    });
    // Named for those who cannot see it: what it sets and what is chosen.
    let name = format!("{label}: {current}");
    ui.interact(ui.min_rect(), Id::unique(("pick", id)), Sense::hover())
        .widget_info(|| WidgetInfo::labeled(ui::Role::ComboBox, true, name.as_str()));
    picked.filter(|at| Some(*at) != selected)
}

/// A button with words.
pub fn button(ui: &mut Ui, look: &Look, text: &str) -> Response {
    let enabled = ui.is_enabled();
    nodalix_nui::ndl::creator::secondary_button_min(ui, &look.shared(), text, enabled, 0.0)
}

/// The button for the main thing on a page.
pub fn primary(ui: &mut Ui, look: &Look, text: &str) -> Response {
    let enabled = ui.is_enabled();
    nodalix_nui::ndl::creator::primary_button_min(ui, &look.shared(), text, enabled, 0.0)
}

/// A button that only shows a picture.
pub fn icon_button(ui: &mut Ui, look: &Look, icon: &str, label: &str) -> Response {
    widgets::icon_button(ui, look, icon, label)
}

/// A value on the right of a row, to read.
pub fn value(ui: &mut Ui, look: &Look, text: &str) {
    ui.add(
        ui::Label::new(
            ui::RichText::new(text)
                .font(look.regular(13.0))
                .color(look.quiet()),
        )
        .truncate()
        .selectable(true),
    );
}

/// A number with a button to each side. Returns the new value.
pub fn spin(
    ui: &mut Ui,
    look: &Look,
    label: &str,
    now: f64,
    (min, max, step): (f64, f64, f64),
) -> Option<f64> {
    let decimals = if step.fract() == 0.0 { 0 } else { 2 };
    let mut value = now;
    spaced(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        // Drawn from the right: more, the number, less.
        ui.add_enabled_ui(now < max, |ui| {
            if widgets::icon_button(ui, look, "plus", &format!("{} {label}", tr("Increase")))
                .clicked()
            {
                value = (now + step).min(max);
            }
        });
        let drag = ui.add_sized(
            vec2(64.0, look.size(28.0)),
            ui::DragValue::new(&mut value)
                .range(min..=max)
                .speed(step / 4.0)
                .max_decimals(decimals),
        );
        ui.ctx()
            .accesskit_node_builder(drag.id, |node| node.set_label(label));
        ui.add_enabled_ui(now > min, |ui| {
            if widgets::icon_button(ui, look, "minus", &format!("{} {label}", tr("Decrease")))
                .clicked()
            {
                value = (now - step).max(min);
            }
        });
    });
    (value != now).then_some(value)
}

/// A slider across `width`. Returns the new value while it is dragged.
pub fn slider(
    ui: &mut Ui,
    label: &str,
    now: f64,
    (min, max, step): (f64, f64, f64),
    width: f32,
) -> Option<f64> {
    let mut value = now;
    let response = ui.add(
        nodalix_nui::ndl::slider::Slider::new(&mut value, min..=max)
            .width(width)
            .show_value(false)
            .step_by(step),
    );
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_label(label));
    response.changed().then_some(value)
}

/// A field to type in, in a row. `password` hides what is typed.
pub fn entry(ui: &mut Ui, look: &Look, text: &mut String, name: &str, password: bool) -> Response {
    let width = (ui.available_width() * 0.62).clamp(140.0, 320.0);
    spaced(ui, |ui| {
        // A height of its own: in a row it would otherwise be as tall as the row, with the
        // words at its top.
        ui.allocate_ui_with_layout(
            vec2(width, look.size(32.0)),
            Layout::left_to_right(Align::Center),
            |ui| {
                nodalix_nui::ndl::creator::field_frame(&look.shared())
                    .inner_margin(ui::Margin::symmetric(9, 0))
                    .show(ui, |ui| {
                        ui.set_width(width - 18.0);
                        let response = ui.add(
                            ui::TextEdit::singleline(text)
                                .password(password)
                                .align(ui::Align2::LEFT_CENTER)
                                .min_size(vec2(0.0, look.size(32.0)))
                                .frame(ui::Frame::NONE)
                                .margin(ui::Margin::ZERO)
                                .hint_text(name)
                                .desired_width(width - 18.0),
                        );
                        ui.ctx()
                            .accesskit_node_builder(response.id, |node| node.set_label(name));
                        response
                    })
                    .inner
            },
        )
        .inner
    })
}

/// A bar filled to `fraction`, across `width`.
pub fn bar(ui: &mut Ui, look: &Look, fraction: f64, width: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 6.0), Sense::hover());
    let round = CornerRadius::same(3);
    ui.painter()
        .rect_filled(rect, round, look.color(look.palette.control_bg_pressed));
    let filled = width * fraction.clamp(0.0, 1.0) as f32;
    if filled > 0.0 {
        ui.painter().rect_filled(
            Rect::from_min_size(rect.min, vec2(filled.max(6.0), 6.0)),
            round,
            look.color(look.palette.accent_default),
        );
    }
    response
}

/// A warning across the page.
pub fn banner(ui: &mut Ui, look: &Look, text: &str) {
    ui::Frame::NONE
        .fill(look.color(look.palette.status_warning_bg))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(ui::Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(
                ui::Label::new(
                    ui::RichText::new(text)
                        .font(look.regular(13.0))
                        .color(look.color(look.palette.status_warning_fg)),
                )
                .wrap(),
            );
        });
}

pub fn spinner(ui: &mut Ui, look: &Look) {
    ui.add(ui::Spinner::new().size(look.size(16.0)).color(look.quiet()));
}

/// A square of one colour that is chosen when pressed.
pub fn swatch(ui: &mut Ui, look: &Look, color: Color32, chosen: bool, label: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(ui::Role::RadioButton, response.enabled(), chosen, label)
    });
    let hover = ui
        .ctx()
        .animate_bool(response.id.with("swatch"), response.hovered());
    ui.painter()
        .circle_filled(rect.center(), 13.0 + hover, color);
    if chosen {
        ui.painter()
            .circle_stroke(rect.center(), 16.0, Stroke::new(1.7, color));
        let mark = Rect::from_center_size(rect.center(), vec2(16.0, 16.0));
        let ink = if ui::Rgba::from(color).intensity() > 0.18 {
            Color32::BLACK
        } else {
            Color32::WHITE
        };
        widgets::icon(ui, mark, "check", ink);
    }
    if response.has_focus() {
        ui.painter()
            .circle_stroke(rect.center(), 19.0, focus_ring(look));
    }
    response.on_hover_text(label)
}

/// A five-pointed star, filled when `filled`.
pub fn star_shape(
    painter: &ui::Painter,
    center: ui::Pos2,
    radius: f32,
    ink: Color32,
    filled: bool,
) {
    let points: Vec<ui::Pos2> = (0..10)
        .map(|i| {
            let angle = std::f32::consts::PI * (i as f32 / 5.0 - 0.5);
            let at = if i % 2 == 0 { radius } else { radius * 0.45 };
            center + vec2(angle.cos(), angle.sin()) * at
        })
        .collect();
    if filled {
        let mut mesh = ui::Mesh::default();
        mesh.colored_vertex(center, ink);
        for point in &points {
            mesh.colored_vertex(*point, ink);
        }
        for i in 0..10 {
            mesh.add_triangle(0, 1 + i, 1 + (i + 1) % 10);
        }
        painter.add(mesh);
    }
    painter.add(ui::Shape::closed_line(points, Stroke::new(1.4, ink)));
}
