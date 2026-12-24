//! The calculator's keys: what is written on each, what it does and how it looks.

use nodalix_nui::theme::{self, Look};
use nodalix_nui::ui::{self, vec2, Align2, CornerRadius, Id, Rect, Role, Sense, Ui, WidgetInfo};

use crate::i18n::tr;

/// What a key does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Press {
    /// Writes this in the expression.
    Write(&'static str),
    /// The decimal mark of the language.
    Decimal,
    Clear,
    Back,
    Equals,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Number,
    Sign,
    Operator,
    Equals,
    Function,
}

pub struct Key {
    pub label: &'static str,
    pub press: Press,
    pub kind: Kind,
}

const fn key(label: &'static str, text: &'static str, kind: Kind) -> Key {
    Key {
        label,
        press: Press::Write(text),
        kind,
    }
}

const fn action(label: &'static str, press: Press, kind: Kind) -> Key {
    Key { label, press, kind }
}

use Kind::{Equals, Function, Number, Operator, Sign};

/// The keys always there, four to a row. The decimal mark's label is set when drawn.
pub const BASIC: [[Key; 4]; 6] = [
    [
        action("C", Press::Clear, Sign),
        action("⌫", Press::Back, Sign),
        key("(", "(", Sign),
        key(")", ")", Sign),
    ],
    [
        key("7", "7", Number),
        key("8", "8", Number),
        key("9", "9", Number),
        key("÷", "÷", Operator),
    ],
    [
        key("4", "4", Number),
        key("5", "5", Number),
        key("6", "6", Number),
        key("×", "×", Operator),
    ],
    [
        key("1", "1", Number),
        key("2", "2", Number),
        key("3", "3", Number),
        key("−", "−", Operator),
    ],
    [
        key("0", "0", Number),
        action(".", Press::Decimal, Number),
        key("%", "%", Number),
        key("+", "+", Operator),
    ],
    [
        key("π", "π", Sign),
        key("√", "√(", Sign),
        key("xʸ", "^", Sign),
        action("=", Press::Equals, Equals),
    ],
];

/// The scientific keys.
pub const SCIENCE: [[Key; 4]; 2] = [
    [
        key("sin", "sin(", Function),
        key("cos", "cos(", Function),
        key("tan", "tan(", Function),
        key("n!", "!", Function),
    ],
    [
        key("ln", "ln(", Function),
        key("log", "log(", Function),
        key("eˣ", "exp(", Function),
        key("Ans", "ans", Function),
    ],
];

/// What a key is called by those who cannot see it.
pub fn name(label: &'static str) -> &'static str {
    match label {
        "C" => tr("Clear"),
        "⌫" => tr("Delete"),
        "=" => tr("Calculate"),
        "Ans" => tr("Last answer"),
        other => other,
    }
}

/// Draws a key in `rect`; `true` when pressed.
pub fn show(ui: &mut Ui, look: &Look, rect: Rect, key: &Key, label: &'static str) -> bool {
    let response = ui.interact(rect, Id::unique(("key", key.label)), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name(label)));
    let ctx = ui.ctx();
    let hover = ctx.animate_bool_responsive(response.id.with("hover"), response.hovered());
    let down = ctx.animate_bool_with_time(
        response.id.with("down"),
        response.is_pointer_button_down_on(),
        0.08,
    );
    let palette = &look.palette;
    let (fill, ink) = match key.kind {
        Number => (palette.surface_panel, palette.text_primary),
        Sign | Function => (palette.surface_sunken, palette.text_primary),
        Operator => (palette.accent_subtle, palette.accent_text),
        Equals => (palette.accent_default, palette.text_on_accent),
    };
    let shape = rect.shrink(down * 1.5);
    let round = CornerRadius::same(12);
    ui.painter().rect_filled(shape, round, look.color(fill));
    // The hand over it, and the press, shade the key.
    let shade = look
        .color(palette.text_primary)
        .gamma_multiply(0.05 * hover + 0.07 * down);
    ui.painter().rect_filled(shape, round, shade);
    if response.has_focus() {
        ui.painter().rect_stroke(
            shape,
            round,
            theme::focus_ring(look),
            ui::StrokeKind::Inside,
        );
    }
    let font = if key.kind == Function {
        look.medium(14.0)
    } else {
        look.medium(19.0)
    };
    if key.press == Press::Back {
        // The arrow with its cross, drawn: few fonts have it.
        backspace(ui, shape.center(), look.color(ink));
    } else {
        ui.painter().text(
            shape.center(),
            Align2::CENTER_CENTER,
            label,
            font,
            look.color(ink),
        );
    }
    response.clicked()
}

fn backspace(ui: &Ui, at: ui::Pos2, ink: ui::Color32) {
    let line = ui::Stroke::new(1.6, ink);
    let outline = [
        vec2(-12.0, 0.0),
        vec2(-5.0, -7.5),
        vec2(11.0, -7.5),
        vec2(11.0, 7.5),
        vec2(-5.0, 7.5),
    ]
    .map(|offset| at + offset);
    ui.painter()
        .add(ui::Shape::closed_line(outline.to_vec(), line));
    for slant in [vec2(3.0, 3.0), vec2(3.0, -3.0)] {
        let middle = at + vec2(2.5, 0.0);
        ui.painter()
            .line_segment([middle - slant, middle + slant], line);
    }
}
