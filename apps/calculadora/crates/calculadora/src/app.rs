//! The calculator's window: the expression and its answer, the keys, and the history.

use calculadora_core::{evaluate, format_number, Angle, Error, CATEGORIES};
use nodalix_nui::dialogs::{Dialog, Dialogs};
use nodalix_nui::theme::Look;
use nodalix_nui::ui::text::{CCursor, CCursorRange};
use nodalix_nui::ui::text_edit::TextEditState;
use nodalix_nui::ui::{
    self, pos2, vec2, Align, Id, Key, Layout, Modifiers, Rect, Ui, UiBuilder, ViewportCommand,
};
use nodalix_nui::widgets::{self, MenuLine};
use nodalix_nui::{accel, window, Screen, Shell};

use crate::converter::Converter;
use crate::i18n::tr;
use crate::keys::{self, Press};

/// The history keeps this many lines.
const HISTORY: usize = 200;
/// Width of the history panel.
const HISTORY_WIDTH: f32 = 240.0;
/// Room between keys.
const BETWEEN: f32 = 6.0;
/// The height of a scientific key.
const SCIENCE_KEY: f32 = 42.0;

pub const SECTIONS: &[nodalix_base::Section] = &[(
    "General",
    &[
        ("Calculate", "Enter"),
        ("Clear", "Escape"),
        ("History", "<Control>h"),
        ("Scientific", "<Control>s"),
        ("Convert units", "<Control>u"),
        ("Copy result", "<Control><Shift>c"),
        ("Close", "<Control>w"),
    ],
)];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Command {
    History,
    Scientific,
    Radians,
    Convert,
    Copy,
    ClearHistory,
    Shortcuts,
    About,
    Close,
}

const KEYS: &[(&str, Command)] = &[
    ("<Control>h", Command::History),
    ("<Control>s", Command::Scientific),
    ("<Control>u", Command::Convert),
    ("<Control><Shift>c", Command::Copy),
    ("<Control>w", Command::Close),
    ("<Control>q", Command::Close),
];

pub struct Calculator {
    pub expression: String,
    /// What `=` could not do, until the expression changes.
    failed: Option<Error>,
    pub angle: Angle,
    ans: f64,
    /// `(expression, shown result)` of each calculation, newest first.
    pub history: Vec<(String, String)>,
    comma: bool,
    pub converter: Converter,
    pub scientific: bool,
    pub show_history: bool,
    /// When the result was last copied.
    copied: Option<f64>,
    dialogs: Dialogs<()>,
    /// The keyboard goes back to the expression.
    focus: bool,
}

fn field() -> Id {
    Id::unique("expression")
}

impl Calculator {
    pub fn new(_shell: &mut Shell) -> Self {
        Self::with(nodalix_base::spanish())
    }

    /// `comma` writes decimals with a comma.
    pub fn with(comma: bool) -> Self {
        Self {
            expression: String::new(),
            failed: None,
            angle: Angle::Degrees,
            ans: 0.0,
            history: Vec::new(),
            comma,
            converter: Converter::default(),
            scientific: false,
            show_history: false,
            copied: None,
            dialogs: Dialogs::default(),
            focus: true,
        }
    }

    // ----- the expression -------------------------------------------------------------------

    fn selection(&self, ctx: &ui::Context) -> (usize, usize) {
        let length = self.expression.chars().count();
        TextEditState::load(ctx, field())
            .and_then(|s| s.cursor.char_range())
            .map_or((length, length), |range| {
                let range = range.as_sorted_char_range();
                (range.start.0.min(length), range.end.0.min(length))
            })
    }

    /// Writes `text` over the characters from `from` to `to`, and leaves the cursor after it.
    fn replace(&mut self, ctx: &ui::Context, from: usize, to: usize, text: &str) {
        let byte = |at: usize| {
            self.expression
                .char_indices()
                .nth(at)
                .map_or(self.expression.len(), |(b, _)| b)
        };
        let range = byte(from)..byte(to);
        self.expression.replace_range(range, text);
        place(ctx, from + text.chars().count());
        self.failed = None;
        self.focus = true;
    }

    pub fn press(&mut self, ctx: &ui::Context, press: Press) {
        let (from, to) = self.selection(ctx);
        match press {
            Press::Write(text) => self.replace(ctx, from, to, text),
            Press::Decimal => self.replace(ctx, from, to, if self.comma { "," } else { "." }),
            Press::Back => {
                let from = if from == to {
                    from.saturating_sub(1)
                } else {
                    from
                };
                self.replace(ctx, from, to, "");
            }
            Press::Clear => {
                self.expression.clear();
                self.failed = None;
                self.focus = true;
            }
            Press::Equals => self.calculate(ctx),
        }
    }

    fn eval(&self) -> Result<f64, Error> {
        evaluate(&self.expression, self.angle, self.ans)
    }

    /// The answer so far, shown under the expression while it is being typed, and whether it is
    /// a mistake.
    pub fn answer(&self) -> (String, bool) {
        if let Some(error) = self.failed {
            return (error_text(error).to_string(), true);
        }
        if self.expression.trim().is_empty() {
            return (String::new(), false);
        }
        match self.eval() {
            Ok(value) => {
                let converted = self.converter.convert(value);
                let shown = format_number(converted.unwrap_or(value), self.comma);
                // What is typed already is the answer: say nothing. A conversion always says it.
                let said = converted.is_none() && shown == self.expression.trim();
                (if said { String::new() } else { shown }, false)
            }
            // An unfinished expression is not worth an error yet.
            Err(Error::Syntax) => (String::new(), false),
            Err(error) => (error_text(error).to_string(), true),
        }
    }

    fn calculate(&mut self, ctx: &ui::Context) {
        self.focus = true;
        if self.expression.trim().is_empty() {
            return;
        }
        match self.eval() {
            Ok(value) => {
                let shown = format_number(value, self.comma);
                self.ans = value;
                self.history
                    .insert(0, (self.expression.trim().to_string(), shown.clone()));
                self.history.truncate(HISTORY);
                self.expression = shown;
                self.failed = None;
                place(ctx, self.expression.chars().count());
            }
            Err(error) => self.failed = Some(error),
        }
    }

    fn copy(&mut self, ctx: &ui::Context) {
        let (answer, mistake) = self.answer();
        let text = if answer.is_empty() || mistake {
            self.expression.clone()
        } else {
            answer
        };
        if !text.is_empty() {
            ctx.copy_text(text);
            self.copied = Some(ctx.input(|i| i.time));
        }
    }

    pub fn run(&mut self, ctx: &ui::Context, command: Command) {
        match command {
            Command::History => self.toggle_history(ctx),
            Command::Scientific => self.scientific = !self.scientific,
            Command::Radians => {
                self.angle = match self.angle {
                    Angle::Degrees => Angle::Radians,
                    Angle::Radians => Angle::Degrees,
                };
                self.failed = None;
            }
            Command::Convert => self.converter.on = !self.converter.on,
            Command::Copy => self.copy(ctx),
            Command::ClearHistory => self.history.clear(),
            Command::Shortcuts => self.dialogs.present(Dialog::Shortcuts(SECTIONS)),
            Command::About => self.dialogs.present(Dialog::About {
                name: tr("Calculator").into(),
                comments: tr("A calculator for Nodalix.").into(),
                version: env!("CARGO_PKG_VERSION"),
                icon: "calculator",
            }),
            Command::Close => ctx.send_viewport_cmd(ViewportCommand::Close),
        }
        self.focus = true;
    }

    /// The window grows by the width of the history when it opens and gives it back when it
    /// closes, so the keys keep their size.
    fn toggle_history(&mut self, ctx: &ui::Context) {
        self.show_history = !self.show_history;
        let size = ctx.content_rect().size();
        let fills = ctx.input(|i| {
            i.viewport().maximized.unwrap_or(false) || i.viewport().fullscreen.unwrap_or(false)
        });
        if !fills {
            let width = if self.show_history {
                size.x + HISTORY_WIDTH
            } else {
                (size.x - HISTORY_WIDTH).max(320.0)
            };
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(width, size.y)));
        }
    }

    // ----- drawing ---------------------------------------------------------------------------

    fn keyboard(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if self.dialogs.is_open() {
            return;
        }
        if let Some(command) = accel::first(&ctx, KEYS) {
            self.run(&ctx, command);
        }
        // A menu keeps its own keys, and so does a button reached with Tab.
        let elsewhere = ui.memory(|m| m.focused().is_some_and(|f| f != field()));
        if ui::Popup::is_any_open(&ctx) || elsewhere {
            return;
        }
        // In the expression, Enter waits for what was typed before it: see `display`.
        let typing = ui.memory(|m| m.has_focus(field()));
        if !typing && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
            self.calculate(&ctx);
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.press(&ctx, Press::Clear);
        }
    }

    fn menu(&self) -> Vec<Vec<MenuLine<'static, Command>>> {
        let spanish = nodalix_base::spanish();
        let line = |icon, label, keys: &str, action| MenuLine {
            icon,
            label,
            shortcut: accel::label(keys, spanish),
            action,
        };
        let ticked = |on: bool| if on { "check" } else { "" };
        vec![
            vec![
                line(
                    ticked(self.scientific),
                    tr("Scientific"),
                    "<Control>s",
                    Command::Scientific,
                ),
                line(
                    ticked(self.angle == Angle::Radians),
                    tr("Radians"),
                    "",
                    Command::Radians,
                ),
                line(
                    ticked(self.converter.on),
                    tr("Convert units"),
                    "<Control>u",
                    Command::Convert,
                ),
            ],
            vec![
                line(
                    "copy",
                    tr("Copy result"),
                    "<Control><Shift>c",
                    Command::Copy,
                ),
                line("delete", tr("Clear history"), "", Command::ClearHistory),
            ],
            vec![
                line("keyboard", tr("Keyboard shortcuts"), "", Command::Shortcuts),
                line("info", tr("About"), "", Command::About),
            ],
        ]
    }

    /// One line of the display: a value to the right, and its unit after it when converting.
    fn line(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        row: Rect,
        unit: Option<bool>,
        value: impl FnOnce(&mut Self, &mut Ui, &Look, f32),
    ) {
        let mut row_ui = ui.new_child(
            UiBuilder::new()
                .id_salt(("display", unit))
                .max_rect(row)
                .layout(Layout::right_to_left(Align::Center)),
        );
        if let Some(from) = unit {
            self.unit_picker(&mut row_ui, look, from);
        }
        let width = row_ui.available_width();
        value(self, &mut row_ui, look, width);
    }

    fn unit_picker(&mut self, ui: &mut Ui, look: &Look, from: bool) {
        let mut chosen = if from {
            self.converter.from
        } else {
            self.converter.to
        };
        let name = if from { tr("From") } else { tr("To") };
        let shown = self.converter.unit(chosen).symbol;
        let combo = ui::ComboBox::from_id_salt(("unit", from))
            .width(58.0)
            .selected_text(ui::RichText::new(shown).font(look.medium(13.0)))
            .show_ui(ui, |ui| {
                for (at, unit) in self.converter.category().units.iter().enumerate() {
                    let text = format!("{} ({})", tr(unit.name), unit.symbol);
                    ui.selectable_value(&mut chosen, at, text);
                }
            });
        ui.ctx()
            .accesskit_node_builder(combo.response.id, |node| node.set_label(name));
        if from {
            self.converter.from = chosen;
        } else {
            self.converter.to = chosen;
        }
    }

    fn category_row(&mut self, ui: &mut Ui, look: &Look, row: Rect) {
        let mut row_ui = ui.new_child(
            UiBuilder::new()
                .id_salt("category")
                .max_rect(row)
                .layout(Layout::left_to_right(Align::Center)),
        );
        let ui = &mut row_ui;
        let mut chosen = self.converter.category;
        let shown = tr(self.converter.category().name);
        let combo = ui::ComboBox::from_id_salt("category")
            .width(150.0)
            .selected_text(ui::RichText::new(shown).font(look.medium(13.0)))
            .show_ui(ui, |ui| {
                for (at, category) in CATEGORIES.iter().enumerate() {
                    ui.selectable_value(&mut chosen, at, tr(category.name));
                }
            });
        ui.ctx().accesskit_node_builder(combo.response.id, |node| {
            node.set_label(tr("Unit of measure"))
        });
        self.converter.choose(chosen);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::icon_button(ui, look, "arrows-vertical", tr("Swap units")).clicked() {
                self.converter.swap();
                self.focus = true;
            }
        });
    }

    /// The expression, its answer and, when converting, the units.
    fn display(&mut self, ui: &mut Ui, look: &Look, rect: Rect) {
        window::island(ui, look, rect);
        let inner = rect.shrink2(vec2(14.0, 8.0));
        let mut top = inner.top();
        if self.converter.on {
            let row = Rect::from_min_size(pos2(inner.left(), top), vec2(inner.width(), 36.0));
            self.category_row(ui, look, row);
            top += 40.0;
        }
        let converting = self.converter.on;
        let written = Rect::from_min_max(
            pos2(inner.left(), top),
            pos2(inner.right(), inner.bottom() - 32.0),
        );
        self.line(
            ui,
            look,
            written,
            converting.then_some(true),
            |this, ui, look, width| {
                let size = look.size(34.0);
                let before = this.expression.clone();
                let edit = ui::TextEdit::singleline(&mut this.expression)
                    .id(field())
                    .frame(ui::Frame::NONE)
                    .margin(ui::Margin::ZERO)
                    .font(look.medium(34.0))
                    .hint_text("0")
                    .align(ui::Align2::RIGHT_CENTER)
                    .desired_width(width)
                    .min_size(vec2(width, size * 1.3));
                let response = ui.add(edit);
                if before != this.expression {
                    this.failed = None;
                }
                ui.ctx()
                    .accesskit_node_builder(field(), |node| node.set_label(tr("Expression")));
                if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    this.calculate(ui.ctx());
                }
                if std::mem::take(&mut this.focus) {
                    response.request_focus();
                }
            },
        );
        let answered = Rect::from_min_max(
            pos2(inner.left(), inner.bottom() - 30.0),
            inner.right_bottom(),
        );
        self.line(
            ui,
            look,
            answered,
            converting.then_some(false),
            |this, ui, look, _| {
                let (answer, mistake) = this.answer();
                let ink = if mistake {
                    look.color(look.palette.status_danger_fg)
                } else {
                    look.quiet()
                };
                let font = look.regular(if mistake { 14.0 } else { 20.0 });
                ui.add(ui::Label::new(ui::RichText::new(answer).font(font).color(ink)).truncate());
            },
        );
    }

    fn keypad(&mut self, ui: &mut Ui, look: &Look, area: Rect) {
        // The scientific keys slide in above the others.
        let science = ui
            .ctx()
            .animate_bool_responsive(Id::unique("science"), self.scientific);
        let extra = science * (SCIENCE_KEY + BETWEEN) * 2.0;
        let width = (area.width() - BETWEEN * 3.0) / 4.0;
        let cell = |row_top: f32, column: usize, height: f32| {
            let left = area.left() + column as f32 * (width + BETWEEN);
            Rect::from_min_size(pos2(left, row_top), vec2(width, height))
        };
        let mut pressed = None;
        if science > 0.01 {
            let mut clipped = ui.new_child(UiBuilder::new().id_salt("science").max_rect(area));
            clipped.set_clip_rect(Rect::from_min_size(area.min, vec2(area.width(), extra)));
            clipped.set_opacity(science);
            if !self.scientific {
                clipped.disable();
            }
            for (row, line) in keys::SCIENCE.iter().enumerate() {
                let top = area.top() + row as f32 * (SCIENCE_KEY + BETWEEN) * science;
                for (column, key) in line.iter().enumerate() {
                    let at = cell(top, column, SCIENCE_KEY);
                    if keys::show(&mut clipped, look, at, key, key.label) {
                        pressed = Some(key.press);
                    }
                }
            }
        }
        let rows = keys::BASIC.len() as f32;
        let height = (area.height() - extra - BETWEEN * (rows - 1.0)) / rows;
        for (row, line) in keys::BASIC.iter().enumerate() {
            let top = area.top() + extra + row as f32 * (height + BETWEEN);
            for (column, key) in line.iter().enumerate() {
                let label = match key.press {
                    Press::Decimal if self.comma => ",",
                    _ => key.label,
                };
                if keys::show(ui, look, cell(top, column, height), key, label) {
                    pressed = Some(key.press);
                }
            }
        }
        if let Some(press) = pressed {
            self.press(ui.ctx(), press);
        }
    }

    fn past(&mut self, ui: &mut Ui, look: &Look, rect: Rect) {
        window::island(ui, look, rect);
        if self.history.is_empty() {
            widgets::empty(ui, look, rect, "history", tr("No calculations yet"));
            return;
        }
        let mut chosen = None;
        let mut list = ui.new_child(
            UiBuilder::new()
                .id_salt("history")
                .max_rect(rect.shrink(6.0)),
        );
        ui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(&mut list, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (at, (expression, value)) in self.history.iter().enumerate() {
                    if entry(ui, look, at, expression, value) {
                        chosen = Some(value.clone());
                    }
                }
            });
        if let Some(value) = chosen {
            let ctx = ui.ctx().clone();
            let (from, to) = self.selection(&ctx);
            self.replace(&ctx, from, to, &value);
        }
    }

    fn draw(&mut self, ui: &mut Ui, shell: &mut Shell) {
        let look = &shell.look;
        let (header, content) = window::frame(ui, look);
        let menu = self.menu();
        let (mut history, mut chosen) = (None, None);
        window::header(
            ui,
            look,
            header,
            // The window is narrow and says what it is by its keys.
            "",
            "",
            |ui| {
                let label = tr("Show or hide the history");
                if widgets::icon_button(ui, look, "history", label).clicked() {
                    history = Some(Command::History);
                }
            },
            |ui| {
                chosen = widgets::menu_button(ui, look, "more-horizontal", tr("Menu"), &menu);
            },
        );
        let ctx = ui.ctx().clone();
        if let Some(command) = history.or(chosen) {
            self.run(&ctx, command);
        }
        let mut rest = content;
        let slide = ctx.animate_bool_responsive(Id::unique("past"), self.show_history);
        if slide > 0.01 {
            let room = HISTORY_WIDTH.min(content.width() - 312.0).max(0.0);
            if room > 0.0 {
                let panel = Rect::from_min_size(
                    content.min,
                    vec2((room - window::GAP) * slide, content.height()),
                );
                self.past(ui, look, panel);
                rest.min.x = panel.right() + window::GAP;
            } else {
                // A window that cannot grow shows the history in place of the keys.
                self.past(ui, look, content);
                window::edges(ui);
                return;
            }
        }
        let tall = 104.0 + if self.converter.on { 40.0 } else { 0.0 };
        let display = Rect::from_min_size(rest.min, vec2(rest.width(), tall));
        self.display(ui, look, display);
        let keys = Rect::from_min_max(pos2(rest.left(), display.bottom() + window::GAP), rest.max);
        self.keypad(ui, look, keys);
        window::edges(ui);
    }
}

/// A line of the history; `true` when clicked.
fn entry(ui: &mut Ui, look: &Look, at: usize, expression: &str, value: &str) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 52.0), ui::Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| {
        ui::WidgetInfo::labeled(ui::Role::Button, enabled, format!("{expression} = {value}"))
    });
    let hover = ui.ctx().animate_bool_responsive(
        response.id.with(at),
        response.hovered() || response.has_focus(),
    );
    ui.painter()
        .rect_filled(rect, 8.0, nodalix_nui::theme::row_fill(look, hover, false));
    let painter = ui.painter_at(rect);
    let right = rect.right() - 10.0;
    painter.text(
        pos2(right, rect.top() + 15.0),
        ui::Align2::RIGHT_CENTER,
        expression,
        look.regular(12.0),
        look.quiet(),
    );
    painter.text(
        pos2(right, rect.top() + 35.0),
        ui::Align2::RIGHT_CENTER,
        value,
        look.medium(17.0),
        look.ink(),
    );
    response.clicked()
}

fn place(ctx: &ui::Context, at: usize) {
    let mut state = TextEditState::load(ctx, field()).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(CCursorRange::one(CCursor::new(at))));
    state.store(ctx, field());
}

fn error_text(error: Error) -> &'static str {
    match error {
        Error::Syntax => tr("Not a valid expression"),
        Error::DivisionByZero => tr("Cannot divide by zero"),
        Error::Domain => tr("Not defined for this value"),
        Error::Overflow => tr("The result is too large"),
        Error::TooLong => tr("The expression is too long"),
        Error::TooDeep => tr("Too many nested parentheses"),
    }
}

impl Screen for Calculator {
    fn ui(&mut self, ui: &mut Ui, shell: &mut Shell) {
        self.keyboard(ui);
        self.draw(ui, shell);
        if let Some(since) = self.copied {
            widgets::toast(ui.ctx(), &shell.look, tr("Copied"), since);
        }
        // None of its dialogs asks anything.
        let _ = self.dialogs.show(ui.ctx(), &shell.look, tr);
    }

    fn title(&self) -> String {
        tr("Calculator").to_string()
    }
}
