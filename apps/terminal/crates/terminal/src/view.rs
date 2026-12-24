// SPDX-License-Identifier: GPL-3.0-or-later
//! One terminal on screen: the grid drawn cell by cell, and the keys and the mouse turned into
//! what its program receives.

use std::ops::Range;

use nodalix_nui::theme::Look;
use nodalix_nui::ui::{
    self, pos2, vec2, Color32, CornerRadius, Event, FontFamily, FontId, Id, Key, Modifiers,
    MouseWheelUnit, PointerButton, Pos2, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo,
};
use terminal_core::alacritty_terminal::grid::Dimensions;
use terminal_core::alacritty_terminal::index::{Column, Line, Point};
use terminal_core::alacritty_terminal::selection::{SelectionRange, SelectionType};
use terminal_core::alacritty_terminal::term::cell::{Cell, Flags};
use terminal_core::alacritty_terminal::term::search::Match;
use terminal_core::alacritty_terminal::term::{Term, TermMode};
use terminal_core::alacritty_terminal::vte::ansi::{CursorShape, Rgb};
use terminal_core::boxes::{self, Weight};
use terminal_core::colors::{mix, Colors, Theme};
use terminal_core::input::{self, Action, Button, Mods, Named};
use terminal_core::keys::{self, Clip};
use terminal_core::session::{Proxy, Search, Session, Size};

use crate::i18n::tr;

/// Room between the grid and the edge of its island.
const PAD: f32 = 8.0;
/// The width of the scroll bar, which lies over that room.
const BAR: f32 = 6.0;
/// Seconds the cursor stays on, and off.
const BLINK: f64 = 0.6;

/// What one terminal remembers about being on screen.
#[derive(Default)]
pub struct View {
    /// Text being composed by an input method, not yet sent.
    preedit: String,
    /// When something was last typed: the cursor stays lit for a moment.
    typed: f64,
    /// The wheel's movement not yet worth a whole line.
    wheel: f32,
    /// The button whose press was reported to the program.
    reported: Option<Button>,
    /// The cell the pointer was last reported at.
    pointed: Option<(usize, usize)>,
    selecting: bool,
    bar: bool,
}

/// How to draw it.
#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// The height of the font in logical pixels.
    pub font: f32,
    pub copy_on_select: bool,
}

/// What happened to it in this frame.
#[derive(Debug, Default)]
pub struct Output {
    /// Pressed with the pointer: it takes the keyboard.
    pub pressed: bool,
    /// Asked for its menu here, over this link.
    pub menu: Option<(Pos2, Option<String>)>,
    /// A link to open.
    pub open: Option<String>,
}

/// The colours of the theme showing now.
pub fn colors(look: &Look) -> Colors {
    let rgb = |c| {
        let c = look.color(c);
        Rgb {
            r: c.r(),
            g: c.g(),
            b: c.b(),
        }
    };
    let p = &look.palette;
    Colors::from_theme(Theme {
        text: rgb(p.text_primary),
        background: rgb(p.surface_panel),
        raised: rgb(p.surface_raised),
        red: rgb(p.status_danger_fg),
        green: rgb(p.status_success_fg),
        yellow: rgb(p.status_warning_fg),
        blue: rgb(p.status_info_fg),
        cyan: rgb(p.accent_text),
        accent: rgb(p.accent_default),
    })
}

fn paint_color(c: Rgb) -> Color32 {
    Color32::from_rgb(c.r, c.g, c.b)
}

fn mods(m: Modifiers) -> Mods {
    Mods {
        shift: m.shift,
        alt: m.alt,
        ctrl: m.ctrl || m.command,
    }
}

fn named_of(key: Key) -> Option<Named> {
    Some(match key {
        Key::Enter => Named::Enter,
        Key::Tab => Named::Tab,
        Key::Backspace => Named::Backspace,
        Key::Escape => Named::Escape,
        Key::ArrowUp => Named::Up,
        Key::ArrowDown => Named::Down,
        Key::ArrowLeft => Named::Left,
        Key::ArrowRight => Named::Right,
        Key::Home => Named::Home,
        Key::End => Named::End,
        Key::PageUp => Named::PageUp,
        Key::PageDown => Named::PageDown,
        Key::Insert => Named::Insert,
        Key::Delete => Named::Delete,
        Key::F1 => Named::Function(1),
        Key::F2 => Named::Function(2),
        Key::F3 => Named::Function(3),
        Key::F4 => Named::Function(4),
        Key::F5 => Named::Function(5),
        Key::F6 => Named::Function(6),
        Key::F7 => Named::Function(7),
        Key::F8 => Named::Function(8),
        Key::F9 => Named::Function(9),
        Key::F10 => Named::Function(10),
        Key::F11 => Named::Function(11),
        Key::F12 => Named::Function(12),
        _ => return None,
    })
}

/// The character a key stands for, for Ctrl and Alt: `symbol_or_name` gives the symbol of
/// punctuation keys, and the name of letters and digits.
fn char_of(key: Key, shift: bool) -> Option<char> {
    if key == Key::Space {
        return Some(' ');
    }
    if key == Key::Minus {
        return Some('-');
    }
    let symbol = key.symbol_or_name();
    let mut chars = symbol.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    Some(if shift { c } else { c.to_ascii_lowercase() })
}

/// The grid inside a rectangle.
#[derive(Clone, Copy)]
struct Grid {
    origin: Pos2,
    cell: ui::Vec2,
    columns: usize,
    lines: usize,
}

impl Grid {
    fn new(ui: &Ui, rect: Rect, font: &FontId) -> Self {
        let sample = ui
            .painter()
            .layout_no_wrap("M".repeat(32), font.clone(), Color32::WHITE);
        let cell = vec2(sample.size().x / 32.0, sample.size().y.ceil());
        let room = rect.size() - vec2(PAD * 2.0, PAD * 2.0);
        Self {
            origin: rect.min + vec2(PAD, PAD),
            cell,
            columns: ((room.x / cell.x) as usize).clamp(2, 1000),
            lines: ((room.y / cell.y) as usize).clamp(1, 500),
        }
    }

    /// The cell under a point, and whether it is on its right half.
    fn at(&self, pos: Pos2) -> (usize, usize, bool) {
        let x = ((pos.x - self.origin.x) / self.cell.x).max(0.0);
        let y = ((pos.y - self.origin.y) / self.cell.y).max(0.0);
        let column = (x as usize).min(self.columns - 1);
        let right = x - column as f32 > 0.5;
        ((column), (y as usize).min(self.lines - 1), right)
    }

    fn rect(&self, column: usize, row: usize, wide: usize) -> Rect {
        let min = self.origin + vec2(column as f32 * self.cell.x, row as f32 * self.cell.y);
        Rect::from_min_size(min, vec2(self.cell.x * wide as f32, self.cell.y))
    }
}

/// Draws the terminal in `rect` and, when `focused`, sends it what is typed.
#[allow(clippy::too_many_arguments)]
pub fn show(
    ui: &mut Ui,
    look: &Look,
    rect: Rect,
    id: Id,
    session: &mut Session,
    view: &mut View,
    search: Option<&mut Search>,
    focused: bool,
    options: Options,
) -> Output {
    let font = FontId::new(options.font, FontFamily::Monospace);
    let grid = Grid::new(ui, rect, &font);
    let pixels = ui.ctx().pixels_per_point();
    let physical = |v: f32| (v * pixels).round().max(1.0) as u16;
    session.resize(Size {
        columns: grid.columns as u16,
        lines: grid.lines as u16,
        cell_width: physical(grid.cell.x),
        cell_height: physical(grid.cell.y),
    });

    let mut out = Output::default();
    let response = ui.interact(rect, id, Sense::click_and_drag());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::MultilineTextInput, enabled, tr("Terminal")));
    if response.is_pointer_button_down_on() || response.clicked() || response.secondary_clicked() {
        response.request_focus();
        out.pressed = true;
    }
    if focused {
        response.request_focus();
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                id,
                ui::EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            );
        });
    }
    let has_keyboard = focused && ui.memory(|m| m.has_focus(id));
    if has_keyboard {
        keyboard(ui, rect, session, view);
    }
    mouse(ui, &response, grid, session, view, options, &mut out);
    paint(ui, look, rect, grid, &font, session, view, search, focused);
    scroll_bar(ui, look, rect, id, grid, session, view);

    if has_keyboard {
        let cursor = {
            let term = session.term.lock();
            let point = term.renderable_content().cursor.point;
            let row = point.line.0 + term.grid().display_offset() as i32;
            grid.rect(point.column.0, row.max(0) as usize, 1)
        };
        ui.output_mut(|o| {
            o.ime = Some(ui::output::IMEOutput {
                owner: id,
                context_generation: 1,
                purpose: ui::IMEPurpose::Terminal,
                rect,
                cursor_rect: cursor,
                should_interrupt_composition: false,
                reset_request: None,
                change_cause: ui::output::ImeChangeCause::Other,
                surrounding_text: ui::output::IMESurroundingText::Unavailable,
            });
        });
    }
    out
}

// ----- keyboard ------------------------------------------------------------------------------

fn copy(ui: &Ui, session: &Session) -> bool {
    let Some(text) = session.selection() else {
        return false;
    };
    ui.ctx().copy_text(text);
    true
}

fn keyboard(ui: &mut Ui, rect: Rect, session: &mut Session, view: &mut View) {
    let events = ui.input(|i| i.events.clone());
    let now = ui.input(|i| i.time);
    let mode = *session.term.lock().mode();
    let typed: Vec<bool> = events.iter().map(|e| matches!(e, Event::Text(_))).collect();
    let has_text = typed.contains(&true);
    // Alt and a key may come with its letter as typed text: it then goes with an escape first.
    let alt = events.iter().any(
        |e| matches!(e, Event::Key { modifiers, pressed: true, .. } if modifiers.alt && !modifiers.ctrl),
    );
    let page = (session.size().lines.max(2) - 1) as i32;
    let mut send = Vec::new();
    for event in events {
        match event {
            Event::Text(text) => {
                if alt {
                    send.push(0x1b);
                }
                send.extend_from_slice(text.as_bytes());
            }
            Event::Ime(ui::ImeEvent::Preedit { text, .. }) => view.preedit = text,
            Event::Ime(ui::ImeEvent::Commit(text)) => {
                view.preedit.clear();
                send.extend(
                    text.chars()
                        .filter(|c| !c.is_control())
                        .collect::<String>()
                        .bytes(),
                );
            }
            Event::Paste(text) => send.extend(input::paste(&text, mode)),
            Event::MiddleClickPaste { pos, text } if rect.contains(pos) => {
                send.extend(input::paste(&text, mode));
            }
            // The keys that only copy, or paste, on keyboards that have them.
            Event::Copy => {
                copy(ui, session);
            }
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                let held = mods(modifiers);
                let clip = match key {
                    Key::C => Some(keys::Key::C),
                    Key::V => Some(keys::Key::V),
                    Key::Insert => Some(keys::Key::Insert),
                    _ => None,
                };
                let clip = clip.and_then(|key| {
                    let mods = keys::Mods {
                        ctrl: held.ctrl,
                        shift: held.shift,
                        alt: held.alt,
                    };
                    let selected = session.selection().is_some();
                    keys::clipboard_key(key, mods, selected).map(|clip| (key, clip))
                });
                match clip {
                    Some((key, Clip::Copy)) => {
                        copy(ui, session);
                        // Ctrl+C again is the interrupt, not a second copy.
                        if key == keys::Key::C {
                            session.clear_selection();
                        }
                        continue;
                    }
                    Some((_, Clip::Paste)) => {
                        ui.ctx()
                            .send_viewport_cmd(ui::ViewportCommand::RequestPaste);
                        continue;
                    }
                    None => {}
                }
                if let Some(named) = named_of(key) {
                    // Shift with these moves through the history, unless a full-screen program
                    // is on.
                    let scroll = (held.shift && !mode.contains(TermMode::ALT_SCREEN))
                        .then_some(match named {
                            Named::PageUp => Some(page),
                            Named::PageDown => Some(-page),
                            Named::Home => Some(i32::MAX / 2),
                            Named::End => Some(i32::MIN / 2),
                            _ => None,
                        })
                        .flatten();
                    match scroll {
                        Some(lines) => session.scroll(lines),
                        None => send.extend(input::named(named, held, mode)),
                    }
                } else if held.ctrl || (held.alt && !has_text) {
                    if let Some(c) = char_of(key, held.shift) {
                        send.extend(input::character(c, held));
                    }
                }
            }
            _ => {}
        }
    }
    if !send.is_empty() {
        view.typed = now;
        session.type_in(send);
    }
}

// ----- mouse ---------------------------------------------------------------------------------

fn button_of(button: PointerButton) -> Option<Button> {
    match button {
        PointerButton::Primary => Some(Button::Left),
        PointerButton::Middle => Some(Button::Middle),
        PointerButton::Secondary => Some(Button::Right),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn mouse(
    ui: &mut Ui,
    response: &ui::Response,
    grid: Grid,
    session: &mut Session,
    view: &mut View,
    options: Options,
    out: &mut Output,
) {
    let mode = *session.term.lock().mode();
    let events = ui.input(|i| i.events.clone());
    let (now_mods, hover) = ui.input(|i| (i.modifiers, i.pointer.latest_pos()));
    // Shift keeps the mouse for selecting, whatever the program asked.
    let program = mode.intersects(TermMode::MOUSE_MODE) && !now_mods.shift;
    let over = response.contains_pointer();
    let mut send = Vec::new();

    for event in &events {
        match event {
            Event::MouseWheel {
                unit,
                delta,
                modifiers,
                ..
            } if over => {
                view.wheel += match unit {
                    MouseWheelUnit::Line => delta.y * 3.0,
                    MouseWheelUnit::Point => delta.y / grid.cell.y,
                    MouseWheelUnit::Page => delta.y * grid.lines as f32,
                };
                let lines = view.wheel.trunc() as i32;
                if lines == 0 {
                    continue;
                }
                view.wheel -= lines as f32;
                let (column, row, _) = hover.map_or((0, 0, false), |p| grid.at(p));
                if program {
                    let button = if lines > 0 {
                        Button::WheelUp
                    } else {
                        Button::WheelDown
                    };
                    // One report per notch, which the programs count as a few lines.
                    for _ in 0..lines.unsigned_abs().div_ceil(3) {
                        send.extend(
                            input::mouse(
                                button,
                                Action::Press,
                                column,
                                row,
                                mods(*modifiers),
                                mode,
                            )
                            .unwrap_or_default(),
                        );
                    }
                } else if let Some(keys) = input::wheel_keys(lines, mode) {
                    send.extend(keys);
                } else {
                    session.scroll(lines);
                }
            }
            Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers,
            } => {
                let Some(button) = button_of(*button) else {
                    continue;
                };
                let (column, row, _) = grid.at(*pos);
                let held = mods(*modifiers);
                let report = if *pressed {
                    (program && over && !modifiers.command).then_some(Action::Press)
                } else {
                    (view.reported == Some(button)).then_some(Action::Release)
                };
                if let Some(action) = report {
                    view.reported = (action == Action::Press).then_some(button);
                    send.extend(
                        input::mouse(button, action, column, row, held, mode).unwrap_or_default(),
                    );
                }
            }
            Event::PointerMoved(pos) if over || view.reported.is_some() => {
                let (column, row, _) = grid.at(*pos);
                if program && view.pointed != Some((column, row)) {
                    let button = view.reported.unwrap_or(Button::None);
                    send.extend(
                        input::mouse(button, Action::Motion, column, row, mods(now_mods), mode)
                            .unwrap_or_default(),
                    );
                }
                view.pointed = Some((column, row));
            }
            _ => {}
        }
    }
    if !send.is_empty() {
        session.write(send);
    }

    let at = response
        .interact_pointer_pos()
        .or(hover)
        .map(|p| grid.at(p));
    let link = (over && !view.selecting)
        .then(|| at.and_then(|(column, row, _)| session.link_at(column, row)))
        .flatten()
        .filter(|url| terminal_core::links::allowed(url));
    if over {
        ui.ctx().set_cursor_icon(if link.is_some() {
            ui::CursorIcon::PointingHand
        } else if program {
            ui::CursorIcon::Default
        } else {
            ui::CursorIcon::Text
        });
    }

    let pressed = ui.input(|i| i.pointer.primary_pressed()) && response.is_pointer_button_down_on();
    if pressed && now_mods.command && link.is_some() {
        // Ctrl and a click opens a link, as in every terminal.
        out.open = link.clone();
    } else if let (false, Some((column, row, right))) = (program, at) {
        if response.triple_clicked() {
            session.select(SelectionType::Lines, column, row, right);
            settle(ui, session, options);
        } else if response.double_clicked() {
            session.select(SelectionType::Semantic, column, row, right);
            settle(ui, session, options);
        } else if pressed {
            if now_mods.shift && session.selection().is_some() {
                session.select_to(column, row, right);
            } else {
                let kind = if now_mods.alt {
                    SelectionType::Block
                } else {
                    SelectionType::Simple
                };
                session.select(kind, column, row, right);
            }
            view.selecting = true;
        } else if view.selecting && response.dragged_by(PointerButton::Primary) {
            // Past the top or the bottom, the view follows.
            if let Some(pos) = response.interact_pointer_pos() {
                let bottom = grid.origin.y + grid.lines as f32 * grid.cell.y;
                if pos.y < grid.origin.y {
                    session.scroll(1);
                    ui.ctx().request_repaint();
                } else if pos.y > bottom {
                    session.scroll(-1);
                    ui.ctx().request_repaint();
                }
            }
            session.select_to(column, row, right);
        }
    }
    if view.selecting && ui.input(|i| i.pointer.primary_released()) {
        view.selecting = false;
        settle(ui, session, options);
    }
    if response.secondary_clicked() && !program {
        if let Some(pos) = response.interact_pointer_pos() {
            out.menu = Some((pos, link));
        }
    }
}

/// A finished selection is what the middle button pastes, and with "copy when selecting" also
/// what Ctrl+V does.
fn settle(ui: &Ui, session: &Session, options: Options) {
    let Some(text) = session.selection() else {
        return;
    };
    if options.copy_on_select {
        ui.ctx().copy_text(text.clone());
    }
    ui.output_mut(|o| {
        o.commands
            .push(ui::OutputCommand::TextSelectionSettled(text));
    });
}

// ----- painting ------------------------------------------------------------------------------

/// What a cell looks like once everything that colours it has had its say.
#[derive(Clone, Copy, PartialEq)]
struct Style {
    text: Color32,
    fill: Option<Color32>,
    bold: bool,
    italic: bool,
}

struct Paint<'a> {
    colors: &'a Colors,
    look: &'a Look,
    selection: Option<SelectionRange>,
    matches: Vec<Match>,
    current: Option<&'a Match>,
}

impl Paint<'_> {
    fn style(&self, term: &Term<Proxy>, cell: &Cell, point: Point) -> Style {
        let mut fg = self.colors.resolve(cell.fg, term.colors());
        let mut bg = self.colors.resolve(cell.bg, term.colors());
        if cell.flags.contains(Flags::INVERSE) {
            std::mem::swap(&mut fg, &mut bg);
        }
        if cell.flags.contains(Flags::DIM) {
            fg = mix(fg, bg, 0.35);
        }
        if cell.flags.contains(Flags::HIDDEN) {
            fg = bg;
        }
        let mut fill = (bg != self.colors.background).then(|| paint_color(bg));
        let mut text = paint_color(fg);
        let wash = |base: Rgb, over: Color32, strength: f32| {
            let over = Rgb {
                r: over.r(),
                g: over.g(),
                b: over.b(),
            };
            Some(paint_color(mix(base, over, strength)))
        };
        let p = &self.look.palette;
        if self.current.is_some_and(|m| m.contains(&point)) {
            fill = wash(bg, self.look.color(p.status_warning_fg), 0.6);
            text = paint_color(self.colors.background);
        } else if self.selection.is_some_and(|s| s.contains(point)) {
            fill = wash(bg, self.look.color(p.accent_default), 0.3);
        } else if self.matches.iter().any(|m| m.contains(&point)) {
            fill = wash(bg, self.look.color(p.status_warning_fg), 0.3);
        }
        Style {
            text,
            fill,
            bold: cell.flags.contains(Flags::BOLD),
            italic: cell.flags.contains(Flags::ITALIC),
        }
    }
}

/// Cells of one style written together.
struct Run {
    columns: Range<usize>,
    text: String,
    style: Style,
}

fn write(ui: &Ui, grid: Grid, font: &FontId, row: usize, run: &Run) {
    if run.text.trim().is_empty() {
        return;
    }
    let at = grid.rect(run.columns.start, row, 1).min;
    let mut format = ui::TextFormat::simple(font.clone(), run.style.text);
    format.italics = run.style.italic;
    let job = ui::text::LayoutJob::single_section(run.text.clone(), format);
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(at, galley.clone(), run.style.text);
    // The fonts have one weight: a bold is the letters written twice, a hair apart.
    if run.style.bold {
        ui.painter()
            .galley(at + vec2(0.6, 0.0), galley, run.style.text);
    }
}

/// A line or block character drawn to the cell. `false` for any other.
fn draw_box(ui: &Ui, cell: Rect, c: char, ink: Color32) -> bool {
    let painter = ui.painter();
    if let Some(blocks) = boxes::blocks(c) {
        for block in blocks {
            let at = |x: f32, y: f32| cell.min + vec2(x * cell.width(), y * cell.height());
            let part = Rect::from_min_max(at(block.left, block.top), at(block.right, block.bottom));
            painter.rect_filled(part, CornerRadius::ZERO, ink.gamma_multiply(block.alpha));
        }
        return true;
    }
    let Some(lines) = boxes::lines(c) else {
        return false;
    };
    let pixel = 1.0 / ui.ctx().pixels_per_point();
    let light = (cell.width() / 8.0 / pixel).round().max(1.0) * pixel;
    // On the pixel grid, so that neighbouring cells meet exactly.
    let snap = |v: f32| (v / pixel).floor() * pixel;
    let centre = pos2(snap(cell.center().x), snap(cell.center().y));
    if lines.rounded {
        let radius = cell.width() / 2.0;
        let dx = if lines.right == Weight::None {
            -1.0
        } else {
            1.0
        };
        let dy = if lines.down == Weight::None {
            -1.0
        } else {
            1.0
        };
        let half = vec2(light / 2.0, light / 2.0);
        let c = centre + half;
        let edge_x = if dx > 0.0 { cell.right() } else { cell.left() };
        let edge_y = if dy > 0.0 { cell.bottom() } else { cell.top() };
        let bend = [
            pos2(c.x, c.y + dy * radius),
            pos2(c.x, c.y),
            pos2(c.x + dx * radius, c.y),
        ];
        painter.add(ui::epaint::QuadraticBezierShape::from_points_stroke(
            bend,
            false,
            Color32::TRANSPARENT,
            Stroke::new(light, ink),
        ));
        painter.line_segment([bend[2], pos2(edge_x, c.y)], Stroke::new(light, ink));
        painter.line_segment([bend[0], pos2(c.x, edge_y)], Stroke::new(light, ink));
        return true;
    }
    let width = |w: Weight| match w {
        Weight::Heavy => light * 2.0,
        _ => light,
    };
    // Each arm goes from its edge of the cell to the middle, as far as closes the joint with the
    // arms across it.
    let offsets = |weight: Weight| -> &[f32] {
        match weight {
            Weight::None => &[],
            Weight::Double => &[-1.0, 1.0],
            _ => &[0.0],
        }
    };
    // Where the line at `side` (-1 or 1; 0 for a single one) of an arm stops in the middle, seen
    // from the edge it comes from: `near` and `far` are the arms across on the side it starts
    // from and ends at, `towards` is 1 for an arm coming from the left or the top.
    let reach = |side: f32, before: Weight, after: Weight, towards: f32| -> f32 {
        let double = before == Weight::Double || after == Weight::Double;
        if double {
            // A double line turns into the near or the far line of the double arm across.
            let turns = if side < 0.0 { before } else { after };
            if side != 0.0 && turns == Weight::Double {
                if towards > 0.0 {
                    0.0
                } else {
                    light
                }
            } else if towards > 0.0 {
                light * 2.0
            } else {
                -light
            }
        } else if towards > 0.0 {
            width(before).max(width(after))
        } else {
            0.0
        }
    };
    for (weight, from_left) in [(lines.left, true), (lines.right, false)] {
        for &side in offsets(weight) {
            let towards = if from_left { 1.0 } else { -1.0 };
            let end = centre.x + reach(side, lines.up, lines.down, towards);
            let (from, to) = if from_left {
                (cell.left(), end)
            } else {
                (end, cell.right())
            };
            let top = centre.y + side * light;
            let area = Rect::from_min_max(pos2(from, top), pos2(to, top + width(weight)));
            painter.rect_filled(area, CornerRadius::ZERO, ink);
        }
    }
    for (weight, from_top) in [(lines.up, true), (lines.down, false)] {
        for &side in offsets(weight) {
            let towards = if from_top { 1.0 } else { -1.0 };
            let end = centre.y + reach(side, lines.left, lines.right, towards);
            let (from, to) = if from_top {
                (cell.top(), end)
            } else {
                (end, cell.bottom())
            };
            let left = centre.x + side * light;
            let area = Rect::from_min_max(pos2(left, from), pos2(left + width(weight), to));
            painter.rect_filled(area, CornerRadius::ZERO, ink);
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn paint(
    ui: &Ui,
    look: &Look,
    rect: Rect,
    grid: Grid,
    font: &FontId,
    session: &mut Session,
    view: &View,
    mut search: Option<&mut Search>,
    focused: bool,
) {
    let colors = colors(look);
    session.set_colors(colors);
    let term = session.term.lock();
    let background = colors.resolve(
        terminal_core::alacritty_terminal::vte::ansi::Color::Named(
            terminal_core::alacritty_terminal::vte::ansi::NamedColor::Background,
        ),
        term.colors(),
    );
    ui.painter()
        .rect_filled(rect, CornerRadius::same(12), paint_color(background));
    let matches = search
        .as_deref_mut()
        .map(|s| Session::matches(&term, s))
        .unwrap_or_default();
    let content = term.renderable_content();
    let how = Paint {
        colors: &colors,
        look,
        selection: content.selection,
        matches,
        current: search.as_deref().and_then(|s| s.current.as_ref()),
    };
    let offset = content.display_offset as i32;
    let cursor = content.cursor;
    let painter = ui.painter();
    for row in 0..grid.lines.min(term.screen_lines()) {
        let line = Line(row as i32 - offset);
        let cells = &term.grid()[line];
        let columns = grid.columns.min(term.columns());
        // Fills first, so that no cell's fill cuts the letter of the one before.
        let mut fill: Option<(usize, Color32)> = None;
        for column in 0..=columns {
            let next = (column < columns)
                .then(|| {
                    how.style(
                        &term,
                        &cells[Column(column)],
                        Point::new(line, Column(column)),
                    )
                    .fill
                })
                .flatten();
            if fill.map(|f| f.1) != next {
                if let Some((start, color)) = fill {
                    let area = grid.rect(start, row, column - start);
                    painter.rect_filled(area, CornerRadius::ZERO, color);
                }
                fill = next.map(|color| (column, color));
            }
        }
        let mut run: Option<Run> = None;
        for column in 0..columns {
            let cell = &cells[Column(column)];
            if cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            let style = how.style(&term, cell, Point::new(line, Column(column)));
            let wide = if cell.flags.contains(Flags::WIDE_CHAR) {
                2
            } else {
                1
            };
            // Only plain letters keep to the grid when written together.
            let plain = (cell.c.is_ascii_graphic() || cell.c == ' ') && cell.zerowidth().is_none();
            let joins = run
                .as_ref()
                .is_some_and(|r| plain && r.style == style && r.columns.end == column);
            if joins {
                if let Some(run) = run.as_mut() {
                    run.text.push(cell.c);
                    run.columns.end += 1;
                }
            } else {
                if let Some(run) = run.take() {
                    write(ui, grid, font, row, &run);
                }
                if plain {
                    run = Some(Run {
                        columns: column..column + 1,
                        text: cell.c.to_string(),
                        style,
                    });
                } else if !draw_box(ui, grid.rect(column, row, wide), cell.c, style.text)
                    && cell.c != '\t'
                {
                    let mut text = cell.c.to_string();
                    text.extend(cell.zerowidth().into_iter().flatten());
                    let mut format = ui::TextFormat::simple(font.clone(), style.text);
                    format.italics = style.italic;
                    let job = ui::text::LayoutJob::single_section(text, format);
                    let galley = ui.painter().layout_job(job);
                    // In the middle of its cell or two, whatever the fallback font's width.
                    let area = grid.rect(column, row, wide);
                    let left = area.left() + (area.width() - galley.size().x) / 2.0;
                    let top = area.center().y - galley.size().y / 2.0;
                    painter.galley(pos2(left.max(area.left()), top), galley, style.text);
                }
            }
            if cell
                .flags
                .intersects(Flags::ALL_UNDERLINES | Flags::STRIKEOUT)
            {
                let area = grid.rect(column, row, wide);
                let ink = cell.underline_color().map_or(style.text, |c| {
                    paint_color(colors.resolve(c, term.colors()))
                });
                if cell.flags.intersects(Flags::ALL_UNDERLINES) {
                    let y = area.bottom() - 1.5;
                    painter.hline(area.x_range(), y, Stroke::new(1.0, ink));
                    if cell.flags.contains(Flags::DOUBLE_UNDERLINE) {
                        painter.hline(area.x_range(), y - 2.5, Stroke::new(1.0, ink));
                    }
                }
                if cell.flags.contains(Flags::STRIKEOUT) {
                    painter.hline(
                        area.x_range(),
                        area.center().y,
                        Stroke::new(1.0, style.text),
                    );
                }
            }
        }
        if let Some(run) = run {
            write(ui, grid, font, row, &run);
        }
    }

    // The cursor.
    let row = cursor.point.line.0 + offset;
    if cursor.shape == CursorShape::Hidden || row < 0 || row as usize >= grid.lines {
        return;
    }
    let cell = &term.grid()[cursor.point];
    let wide = if cell.flags.contains(Flags::WIDE_CHAR) {
        2
    } else {
        1
    };
    let area = grid.rect(cursor.point.column.0, row as usize, wide);
    let ink = paint_color(
        term.colors()[terminal_core::alacritty_terminal::vte::ansi::NamedColor::Cursor]
            .unwrap_or(colors.cursor),
    );
    if !view.preedit.is_empty() {
        let galley = painter.layout_no_wrap(view.preedit.clone(), font.clone(), how.look.ink());
        let under = Rect::from_min_size(area.min, galley.size());
        painter.rect_filled(under, CornerRadius::ZERO, paint_color(background));
        painter.galley(area.min, galley, how.look.ink());
        painter.hline(under.x_range(), under.bottom() - 1.0, Stroke::new(1.0, ink));
        return;
    }
    if !focused || !ui.input(|i| i.viewport().focused.unwrap_or(true)) {
        painter.rect_stroke(
            area,
            CornerRadius::ZERO,
            Stroke::new(1.0, ink),
            StrokeKind::Inside,
        );
        return;
    }
    if term.cursor_style().blinking {
        let since = ui.input(|i| i.time) - view.typed;
        let phase = (since / BLINK).floor();
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs_f64(
                ((phase + 1.0) * BLINK - since).max(0.02),
            ));
        if phase as i64 % 2 == 1 {
            return;
        }
    }
    match cursor.shape {
        CursorShape::Beam => {
            let beam = Rect::from_min_size(area.min, vec2(2.0, area.height()));
            painter.rect_filled(beam, CornerRadius::ZERO, ink);
        }
        CursorShape::Underline => {
            let line = Rect::from_min_max(pos2(area.left(), area.bottom() - 2.0), area.max);
            painter.rect_filled(line, CornerRadius::ZERO, ink);
        }
        CursorShape::HollowBlock => {
            painter.rect_stroke(
                area,
                CornerRadius::ZERO,
                Stroke::new(1.0, ink),
                StrokeKind::Inside,
            );
        }
        _ => {
            painter.rect_filled(area, CornerRadius::ZERO, ink);
            if !cell.c.is_whitespace() && !draw_box(ui, area, cell.c, paint_color(background)) {
                let galley = painter.layout_no_wrap(
                    cell.c.to_string(),
                    font.clone(),
                    paint_color(background),
                );
                painter.galley(area.min, galley, paint_color(background));
            }
        }
    }
}

/// The bar at the right edge, when there is history: where the view is, and a handle to move it.
fn scroll_bar(
    ui: &mut Ui,
    look: &Look,
    rect: Rect,
    id: Id,
    grid: Grid,
    session: &Session,
    view: &mut View,
) {
    let (history, offset) = session.history();
    if history == 0 {
        return;
    }
    let track = Rect::from_min_max(
        pos2(rect.right() - BAR - 3.0, rect.top() + 6.0),
        pos2(rect.right() - 3.0, rect.bottom() - 6.0),
    );
    let response = ui.interact(track.expand(3.0), id.with("bar"), Sense::click_and_drag());
    let total = (history + grid.lines) as f32;
    let length = (track.height() * grid.lines as f32 / total).max(24.0);
    let travel = (track.height() - length).max(1.0);
    if let Some(pos) = response
        .interact_pointer_pos()
        .filter(|_| response.is_pointer_button_down_on())
    {
        // The middle of the handle goes where the pointer is.
        let part = ((pos.y - track.top() - length / 2.0) / travel).clamp(0.0, 1.0);
        let wanted = ((1.0 - part) * history as f32).round() as i32;
        session.scroll(wanted - offset as i32);
        view.bar = true;
        ui.ctx().request_repaint();
    } else {
        view.bar = false;
    }
    let lit = view.bar || response.hovered() || offset > 0;
    let show = ui.ctx().animate_bool_responsive(id.with("lit"), lit);
    if show == 0.0 {
        return;
    }
    let top = track.top() + travel * (history - offset.min(history)) as f32 / history as f32;
    ui.painter().rect_filled(
        Rect::from_min_size(pos2(track.left(), top), vec2(BAR, length)),
        CornerRadius::same(3),
        look.faint().gamma_multiply(0.7 * show),
    );
}
