//! The pieces of a card with things to fill in: framed fields, rows of a form and the buttons at
//! the foot. The words come from the app, in the person's language.

use eframe::egui::{
    self, pos2, vec2, Align, Align2, Context, CornerRadius, Id, Key, Layout, Margin, Modifiers,
    Rect, Response, Ui, UiBuilder,
};
use nodalia_theme::creator;
use nodalix_base::{format_time, parse_time, COLORS};

use crate::dialogs::{heading, sheet};
use crate::theme::Look;
use crate::widgets;

/// A framed line, or a few, to type in.
pub fn field(ui: &mut Ui, look: &Look, text: &mut String, name: &str, rows: usize) -> Response {
    let response = creator::field_frame(&look.shared())
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let edit = if rows > 1 {
                egui::TextEdit::multiline(text).desired_rows(rows)
            } else {
                egui::TextEdit::singleline(text)
                    .align(Align2::LEFT_CENTER)
                    .min_size(vec2(0.0, 20.0))
            };
            ui.add(
                edit.frame(egui::Frame::NONE)
                    .margin(Margin::ZERO)
                    .hint_text(name)
                    .desired_width(f32::INFINITY),
            )
        })
        .inner;
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_label(name));
    response
}

/// Enter in the card's main field, or with nothing focused, accepts it.
pub fn enter(ui: &Ui, main: &Response) -> bool {
    (main.lost_focus() || ui.memory(|m| m.focused().is_none()))
        && ui.input(|i| i.key_pressed(Key::Enter))
}

/// A row of a form: what it is on the left, the control on the right.
pub fn row(ui: &mut Ui, look: &Look, label: &str, control: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(32.0);
        ui.label(
            egui::RichText::new(label)
                .font(look.regular(13.5))
                .color(look.ink()),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), control);
    });
}

/// A time of day typed as `18:30`. `minute` keeps the last one that could be read.
pub fn time(ui: &mut Ui, look: &Look, text: &mut String, minute: &mut u16, name: &str) {
    let readable = parse_time(text).is_some();
    let mut edit = egui::TextEdit::singleline(text)
        .desired_width(62.0)
        .align(Align2::CENTER_CENTER);
    if !readable {
        edit = edit.text_color(look.color(look.palette.status_danger_fg));
    }
    let response = ui.add(edit);
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_label(name));
    if let Some(read) = parse_time(text) {
        *minute = read;
    }
    if response.lost_focus() {
        *text = format_time(*minute);
    }
}

/// What the buttons at the foot of a card say.
#[derive(Clone, Copy)]
pub struct Buttons<'a> {
    pub accept: &'a str,
    pub cancel: &'a str,
    /// A button on the left that removes what the card edits.
    pub delete: Option<&'a str>,
}

/// Which button was pressed.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Pressed {
    pub accept: bool,
    pub delete: bool,
    pub cancel: bool,
}

pub fn foot(ui: &mut Ui, look: &Look, words: Buttons, ready: bool) -> Pressed {
    let shared = look.shared();
    let mut pressed = Pressed::default();
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        if let Some(delete) = words.delete {
            pressed.delete = creator::secondary_button(ui, &shared, delete, true).clicked();
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            pressed.accept = creator::primary_button(ui, &shared, words.accept, ready).clicked();
            pressed.cancel = creator::secondary_button(ui, &shared, words.cancel, true).clicked();
        });
    });
    pressed
}

/// The line at the foot of a list where something new is typed. `true` when Enter was pressed
/// in it; the keyboard stays there for the next one.
pub fn add_line(
    ui: &mut Ui,
    look: &Look,
    row: Rect,
    id: Id,
    text: &mut String,
    hint: &str,
    name: &str,
) -> (Response, bool) {
    ui.painter().rect_filled(
        row,
        CornerRadius::same(10),
        look.color(look.palette.surface_sunken),
    );
    widgets::icon(
        ui,
        Rect::from_center_size(pos2(row.left() + 18.0, row.center().y), vec2(16.0, 16.0)),
        "plus",
        look.quiet(),
    );
    let field = Rect::from_min_max(row.min + vec2(34.0, 0.0), row.max - vec2(10.0, 0.0));
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt(id)
            .max_rect(field)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let response = child.add(
        egui::TextEdit::singleline(text)
            .id(id)
            .frame(egui::Frame::NONE)
            .margin(Margin::ZERO)
            .align(Align2::LEFT_CENTER)
            .hint_text(hint)
            .desired_width(field.width())
            .min_size(vec2(field.width(), 22.0)),
    );
    child
        .ctx()
        .accesskit_node_builder(id, |node| node.set_label(name));
    // Taken, not only read: a notice this opens must not be closed by the same Enter.
    let entered =
        response.lost_focus() && child.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
    if entered {
        response.request_focus();
    }
    (response, entered)
}

/// The card that names something and gives it a colour: a list, a calendar.
pub struct NameColor {
    pub name: String,
    pub color: String,
    /// Not drawn yet: the name takes the keyboard when it is.
    fresh: bool,
}

/// What became of a [`NameColor`] card in this frame.
pub enum Outcome {
    Open,
    /// Left without a change.
    Left,
    Accepted(String, String),
    Deleted,
}

impl NameColor {
    /// An empty name takes the first colour.
    pub fn new(name: &str, color: &str) -> Self {
        Self {
            name: name.to_string(),
            color: if color.is_empty() {
                COLORS[0].to_string()
            } else {
                color.to_string()
            },
            fresh: true,
        }
    }

    /// `id` must be new for each card opened; `title` and `field_name` head it and name its field.
    pub fn show(
        &mut self,
        ctx: &Context,
        look: &Look,
        id: Id,
        title: &str,
        field_name: &str,
        words: Buttons,
    ) -> Outcome {
        let mut outcome = Outcome::Open;
        let left = sheet(ctx, look, id, 380.0, |ui| {
            heading(ui, look, title);
            let name = field(ui, look, &mut self.name, field_name, 1);
            if std::mem::take(&mut self.fresh) {
                name.request_focus();
            }
            ui.add_space(10.0);
            widgets::swatches(ui, look, COLORS, &mut self.color);
            let ready = !self.name.trim().is_empty();
            let entered = enter(ui, &name);
            let pressed = foot(ui, look, words, ready);
            if pressed.cancel {
                outcome = Outcome::Left;
            } else if pressed.delete {
                outcome = Outcome::Deleted;
            } else if ready && (pressed.accept || entered) {
                outcome = Outcome::Accepted(self.name.trim().to_string(), self.color.clone());
            }
        });
        if left && matches!(outcome, Outcome::Open) {
            outcome = Outcome::Left;
        }
        outcome
    }
}
