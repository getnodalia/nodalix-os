//! Text and code on screen: only the rows that can be seen are drawn, so a file of any length is
//! as quick as a short one. The keyboard, the pointer and input methods are handled here. The
//! Text Editor writes with it; Preview reads with it.

use std::ops::Range;

use editor_core::buffer::{Buffer, Kind, Move};
use editor_core::highlight::{Colouring, Span};
use editor_core::layout::{self, Layout};
use nodalix_base::translate;
use nodalix_nui::theme::Look;
use nodalix_nui::ui::{
    self, pos2, vec2, Color32, CornerRadius, Event, EventFilter, FontId, Id, ImeEvent, Key,
    Modifiers, Pos2, Rect, Role, Sense, Stroke, Ui, WidgetInfo,
};

const ES: &[(&str, &str)] = &[("Text", "Texto")];

/// Lines coloured per frame when catching up with a jump far into a file.
const BUDGET: usize = 600;
const TOP: f32 = 6.0;
const LEFT: f32 = 10.0;

#[derive(Clone, Copy)]
pub struct Options {
    pub wrap: bool,
    pub numbers: bool,
    pub size: f32,
    /// Whether Tab writes a tab, as Makefiles want, and not spaces.
    pub tabs: bool,
    /// Text that is only read: it can be selected and copied, and nothing changes it.
    pub read_only: bool,
}

#[derive(Default)]
pub struct View {
    layout: Layout,
    /// What an input method is composing, shown at the cursor until it is done.
    preedit: String,
    /// Bring the cursor into sight.
    pub reveal: bool,
    /// When the cursor last moved, so that it does not blink while typing.
    moved: f64,
    /// Rows that fit on screen, for Page Up and Down.
    page: usize,
}

/// A row ready to draw: the text with its tabs as spaces, and where each character went.
struct Drawn {
    text: String,
    /// The index in `text` (in characters) of each character of the row, and of its end.
    places: Vec<usize>,
}

fn drawn(line: &str, row: layout::Row) -> Drawn {
    let mut text = String::new();
    let mut places = Vec::with_capacity(row.end - row.start + 1);
    let mut count = 0;
    for unit in layout::units(line, row) {
        // Interior scalars share the first hit target. min_by_key returns
        // its earliest index, even for an emoji joined with ZWJ.
        let len = unit.source.chars().count();
        places.extend(std::iter::repeat_n(count, len));
        unit.append_to(&mut text);
        count += if unit.source == "\t" { unit.width } else { len };
    }
    places.push(count);
    Drawn { text, places }
}

#[cfg(test)]
mod row_tests {
    use super::*;

    #[test]
    fn paint_and_mouse_share_cluster_starts_and_tab_stops() {
        let row = layout::Row { start: 1, end: 8 };
        let line = "中a👩‍💻\te\u{301}x";
        let d = drawn(line, row);
        assert_eq!(d.text, "a👩‍💻 e\u{301}");
        assert_eq!(d.places, [0, 1, 1, 1, 4, 5, 5, 7]);
        let bytes: Vec<_> = layout::units(line, row).map(|u| u.byte).collect();
        assert_eq!(bytes, [3, 4, 15, 16]);
    }
}

/// The colours of a row, from those of its line, as runs of the drawn text.
fn job(
    line: &str,
    row: layout::Row,
    spans: &[Span],
    font: &FontId,
    ink: Color32,
) -> ui::text::LayoutJob {
    let mut job = ui::text::LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    let push = |job: &mut ui::text::LayoutJob, text: &str, color| {
        job.append(text, 0.0, ui::TextFormat::simple(font.clone(), color));
    };
    let mut run = String::new();
    let mut color = ink;
    for (index, unit) in layout::units(line, row).enumerate() {
        let byte = unit.byte;
        let next = spans
            .iter()
            .find(|(range, _)| range.contains(&byte))
            .map_or(ink, |(_, [r, g, b])| Color32::from_rgb(*r, *g, *b));
        if index > 0 && next != color {
            push(&mut job, &run, color);
            run.clear();
        }
        color = next;
        unit.append_to(&mut run);
    }
    push(&mut job, &run, color);
    job
}

/// What the person did this frame that the window should know about.
#[derive(Default)]
pub struct Output {
    pub changed: bool,
}

impl View {
    /// Draws `buffer` in what is left of `ui`. `marks` are places to highlight, in order.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        id: Id,
        ui: &mut Ui,
        look: &Look,
        buffer: &mut Buffer,
        colouring: &mut Option<Colouring>,
        options: Options,
        marks: &[Range<usize>],
        focus: bool,
    ) -> Output {
        let font = FontId::monospace(look.size(options.size));
        let sample = ui
            .painter()
            .layout_no_wrap("0000000000".into(), font.clone(), look.ink());
        let cell = sample.size().x / 10.0;
        let row_height = (sample.size().y * 1.12).ceil();
        let area = ui.available_rect_before_wrap();
        let digits = buffer.lines().to_string().len().max(2);
        let gutter = if options.numbers {
            cell * digits as f32 + 22.0
        } else {
            0.0
        };
        let cols = options
            .wrap
            .then(|| ((area.width() - gutter - LEFT * 2.0 - 8.0) / cell).max(8.0) as usize);
        self.update(buffer, colouring, cols);

        if focus {
            ui.memory_mut(|m| m.request_focus(id));
        }
        let focused = ui.memory(|m| m.has_focus(id));
        let mut output = Output::default();
        if focused {
            let before = (buffer.version(), buffer.selection());
            self.keys(ui, buffer, options);
            if (buffer.version(), buffer.selection()) != before {
                output.changed = buffer.version() != before.0;
                self.reveal = true;
                self.moved = ui.input(|i| i.time);
                self.update(buffer, colouring, cols);
            }
        }

        ui.painter()
            .rect_filled(area, 0.0, look.color(look.palette.surface_panel));
        ui::ScrollArea::both()
            .id_salt(id)
            .auto_shrink(false)
            .show_viewport(ui, |ui, viewport| {
                let width = match cols {
                    Some(_) => ui.available_width(),
                    None => (gutter + LEFT * 2.0 + cell * (self.layout.widest() + 2) as f32)
                        .max(ui.available_width()),
                };
                let height = (TOP * 2.0 + row_height * self.layout.total() as f32)
                    .max(ui.available_height());
                let (content, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
                let seen = ui.clip_rect();
                let origin = content.min + vec2(gutter + LEFT, TOP);
                self.page = (viewport.height() / row_height).max(2.0) as usize - 1;

                let response = ui.interact(seen, id, Sense::click_and_drag());
                let enabled = ui.is_enabled();
                response.widget_info(|| {
                    WidgetInfo::labeled(Role::MultilineTextInput, enabled, translate("Text", ES))
                });
                self.pointer(ui, &response, buffer, origin, cell, row_height, &font);

                let first = ((viewport.min.y - TOP) / row_height).floor().max(0.0) as usize;
                let last = (((viewport.max.y - TOP) / row_height).ceil() as usize)
                    .min(self.layout.total());
                self.paint(
                    ui,
                    look,
                    buffer,
                    colouring,
                    marks,
                    cols,
                    first..last,
                    origin,
                    seen,
                    gutter,
                    cell,
                    row_height,
                    &font,
                    focused && !options.read_only,
                );

                let (row, col) = self.layout.place(buffer, buffer.selection().head);
                let cursor = Rect::from_min_size(
                    origin + vec2(col as f32 * cell, row as f32 * row_height),
                    vec2(2.0, row_height),
                );
                if std::mem::take(&mut self.reveal) {
                    ui.scroll_to_rect(cursor.expand2(vec2(cell * 4.0 + gutter, row_height)), None);
                }
                if focused {
                    ui.memory_mut(|m| {
                        m.set_focus_lock_filter(
                            id,
                            EventFilter {
                                tab: true,
                                horizontal_arrows: true,
                                vertical_arrows: true,
                                escape: false,
                            },
                        );
                    });
                }
                if focused && !options.read_only {
                    let to_global = ui
                        .ctx()
                        .layer_transform_to_global(ui.layer_id())
                        .unwrap_or_default();
                    // Turns the input method on, and tells it where to show its choices.
                    ui.output_mut(|o| {
                        o.ime = Some(ui::output::IMEOutput {
                            owner: id,
                            context_generation: 1,
                            purpose: ui::IMEPurpose::Normal,
                            rect: to_global * seen,
                            cursor_rect: to_global * cursor,
                            should_interrupt_composition: false,
                            reset_request: None,
                            change_cause: ui::output::ImeChangeCause::Other,
                            surrounding_text: ui::output::IMESurroundingText::Unavailable,
                        });
                    });
                }
            });
        output
    }

    /// Takes in what changed in the text, from here or from the window.
    fn update(
        &mut self,
        buffer: &mut Buffer,
        colouring: &mut Option<Colouring>,
        cols: Option<usize>,
    ) {
        let changed = buffer.take_changed();
        if let (Some(colouring), Some(changed)) = (colouring.as_mut(), changed) {
            colouring.changed(changed.first);
        }
        self.layout.update(buffer, cols, changed);
    }

    fn keys(&mut self, ui: &Ui, buffer: &mut Buffer, options: Options) {
        let events = ui.input(|i| {
            i.filtered_events(&EventFilter {
                tab: true,
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: false,
            })
        });
        for event in events {
            if options.read_only && !matches!(event, Event::Copy | Event::Key { pressed: true, .. })
            {
                continue;
            }
            match event {
                Event::Text(text) if !text.chars().any(char::is_control) => {
                    buffer.insert(&text, Kind::Typing);
                }
                Event::Paste(text) => buffer.insert(&text.replace("\r\n", "\n"), Kind::Other),
                Event::Copy => {
                    if let Some(text) = buffer.selected() {
                        ui.ctx().copy_text(text);
                    }
                }
                Event::Cut => {
                    if let Some(text) = buffer.selected() {
                        ui.ctx().copy_text(text);
                        buffer.delete(false);
                    }
                }
                Event::Ime(ImeEvent::Preedit { text, .. }) => self.preedit = text,
                Event::Ime(ImeEvent::Commit(text)) => {
                    self.preedit.clear();
                    if !text.is_empty() && !text.chars().any(char::is_control) {
                        buffer.insert(&text, Kind::Typing);
                    }
                }
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if self.preedit.is_empty() => self.key(buffer, key, modifiers, options),
                _ => {}
            }
        }
    }

    fn key(&mut self, buffer: &mut Buffer, key: Key, modifiers: Modifiers, options: Options) {
        let (command, shift) = (modifiers.command, modifiers.shift);
        let reads = matches!(
            key,
            Key::ArrowLeft
                | Key::ArrowRight
                | Key::ArrowUp
                | Key::ArrowDown
                | Key::PageUp
                | Key::PageDown
                | Key::Home
                | Key::End
        ) || (command && key == Key::A);
        if modifiers.alt || (options.read_only && !reads) {
            return;
        }
        if matches!(
            key,
            Key::ArrowUp | Key::ArrowDown | Key::PageUp | Key::PageDown
        ) {
            // Typing just before may have moved the rows about.
            if let Some(changed) = buffer.take_changed() {
                self.layout
                    .update(buffer, self.layout.cols(), Some(changed));
                buffer.keep_changed(changed);
            }
        }
        match key {
            Key::ArrowLeft if command => buffer.go(Move::WordLeft, shift),
            Key::ArrowRight if command => buffer.go(Move::WordRight, shift),
            Key::ArrowLeft => buffer.go(Move::Left, shift),
            Key::ArrowRight => buffer.go(Move::Right, shift),
            Key::ArrowUp if !command => self.layout.vertical(buffer, -1, shift),
            Key::ArrowDown if !command => self.layout.vertical(buffer, 1, shift),
            Key::PageUp if !command => {
                self.layout.vertical(buffer, -(self.page as isize), shift);
            }
            Key::PageDown if !command => {
                self.layout.vertical(buffer, self.page as isize, shift);
            }
            Key::Home if command => buffer.go(Move::Start, shift),
            Key::End if command => buffer.go(Move::End, shift),
            Key::Home => buffer.go(Move::LineStart, shift),
            Key::End => buffer.go(Move::LineEnd, shift),
            Key::Backspace => buffer.backspace(command),
            Key::Delete if !shift => buffer.delete(command),
            Key::Enter if !command => buffer.newline(),
            Key::Tab if command => {}
            Key::Tab if shift => buffer.outdent(),
            Key::Tab => buffer.tab(options.tabs),
            Key::A if command => buffer.select_all(),
            Key::Z if command && shift => {
                buffer.redo();
            }
            Key::Z if command => {
                buffer.undo();
            }
            Key::Y if command => {
                buffer.redo();
            }
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn pointer(
        &mut self,
        ui: &Ui,
        response: &ui::Response,
        buffer: &mut Buffer,
        origin: Pos2,
        cell: f32,
        row_height: f32,
        font: &FontId,
    ) {
        if response.hovered() {
            ui.ctx().set_cursor_icon(ui::CursorIcon::Text);
        }
        let Some(at) = response.interact_pointer_pos() else {
            return;
        };
        let pressed =
            response.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed());
        if pressed || response.clicked() {
            response.request_focus();
        }
        let position = |view: &Self| view.position(ui, buffer, at, origin, cell, row_height, font);
        if response.triple_clicked() {
            let range = buffer.line_range(position(self));
            buffer.select(range.start, range.end);
        } else if response.double_clicked() {
            let range = buffer.word_at(position(self));
            buffer.select(range.start, range.end);
        } else if pressed {
            let head = position(self);
            let anchor = if ui.input(|i| i.modifiers.shift) {
                buffer.selection().anchor
            } else {
                head
            };
            buffer.select(anchor, head);
        } else if response.dragged_by(ui::PointerButton::Primary) {
            let head = position(self);
            let anchor = buffer.selection().anchor;
            if head != buffer.selection().head {
                buffer.select(anchor, head);
                self.reveal = true;
            }
        } else {
            return;
        }
        self.moved = ui.input(|i| i.time);
    }

    /// The position under a point of the screen.
    #[allow(clippy::too_many_arguments)]
    fn position(
        &self,
        ui: &Ui,
        buffer: &Buffer,
        at: Pos2,
        origin: Pos2,
        cell: f32,
        row_height: f32,
        font: &FontId,
    ) -> usize {
        let row = ((at.y - origin.y) / row_height).floor().max(0.0) as usize;
        if row >= self.layout.total() {
            return buffer.len();
        }
        let col = ((at.x - origin.x) / cell).round().max(0.0) as usize;
        let near = self.layout.at(buffer, row, col);
        // Wide letters are not always two cells: ask the drawn text.
        let line = buffer.line_of(near);
        let text = buffer.line(line);
        if text.is_ascii() {
            return near;
        }
        let (_, index) = self.layout.line_at(row);
        let rows = layout::rows(&text, self.layout.cols());
        let part = rows[index.min(rows.len() - 1)];
        let drawn = drawn(&text, part);
        let galley = ui
            .painter()
            .layout_no_wrap(drawn.text, font.clone(), Color32::WHITE);
        let hit = galley.cursor_from_pos(vec2(at.x - origin.x, 0.0)).index.0;
        let offset = drawn
            .places
            .iter()
            .enumerate()
            .min_by_key(|(_, place)| place.abs_diff(hit))
            .map_or(0, |(offset, _)| offset);
        buffer.line_start(line) + part.start + offset
    }

    #[allow(clippy::too_many_arguments)]
    fn paint(
        &mut self,
        ui: &Ui,
        look: &Look,
        buffer: &Buffer,
        colouring: &mut Option<Colouring>,
        marks: &[Range<usize>],
        cols: Option<usize>,
        visible: Range<usize>,
        origin: Pos2,
        seen: Rect,
        gutter: f32,
        cell: f32,
        row_height: f32,
        font: &FontId,
        focused: bool,
    ) {
        let painter = ui.painter();
        let accent = look.color(look.palette.accent_default);
        let selection = buffer.selection();
        let chosen = selection.range();
        let cursor_line = buffer.line_of(selection.head);
        let brackets = buffer.matching_bracket();
        let mut budget = BUDGET;
        let mut current: Option<(usize, String, Vec<layout::Row>)> = None;
        let mut numbers = Vec::new();
        let mut cursor_drawn = None;
        for row in visible {
            let (line, index) = self.layout.line_at(row);
            if current.as_ref().is_none_or(|c| c.0 != line) {
                let text = buffer.line(line);
                let rows = layout::rows(&text, cols);
                current = Some((line, text, rows));
            }
            let Some((_, text, rows)) = &current else {
                continue;
            };
            let part = rows[index.min(rows.len() - 1)];
            let top = origin.y + row as f32 * row_height;
            if line == cursor_line && chosen.is_empty() && focused {
                painter.rect_filled(
                    Rect::from_min_max(
                        pos2(seen.left(), top),
                        pos2(seen.right(), top + row_height),
                    ),
                    0.0,
                    look.color(look.palette.surface_sunken),
                );
            }
            let spans = colouring.as_mut().and_then(|c| {
                c.line(buffer.rope(), line, &mut budget)
                    .map(<[Span]>::to_vec)
            });
            if colouring.is_some() && spans.is_none() {
                ui.ctx().request_repaint();
            }
            let galley = painter.layout_job(job(
                text,
                part,
                spans.as_deref().unwrap_or_default(),
                font,
                look.ink(),
            ));
            let places = drawn(text, part).places;
            let start = buffer.line_start(line) + part.start;
            let end = buffer.line_start(line) + part.end;
            let x = |pos: usize| {
                let offset = pos.clamp(start, end) - start;
                origin.x
                    + galley
                        .pos_from_cursor(ui::text::CCursor::new(places[offset]))
                        .min
                        .x
            };
            let last_of_line = index + 1 >= rows.len();
            let fill = |range: &Range<usize>, color: Color32| {
                // A selected line ending shows as a little more past the text.
                let ends = last_of_line && range.start <= end && range.end > end;
                if range.start < end && range.end > start || ends {
                    let right = x(range.end) + if ends { cell * 0.6 } else { 0.0 };
                    painter.rect_filled(
                        Rect::from_min_max(
                            pos2(x(range.start), top),
                            pos2(right, top + row_height),
                        ),
                        CornerRadius::ZERO,
                        color,
                    );
                }
            };
            let from = marks.partition_point(|m| m.end <= start);
            for mark in marks[from..].iter().take_while(|m| m.start < end) {
                fill(
                    mark,
                    look.color(look.palette.status_warning_fg)
                        .gamma_multiply(0.3),
                );
            }
            fill(
                &chosen,
                accent.gamma_multiply(if focused { 0.3 } else { 0.18 }),
            );
            if let Some((a, b)) = brackets {
                for at in [a, b] {
                    if at >= start && at < end {
                        painter.rect_stroke(
                            Rect::from_min_max(
                                pos2(x(at), top + 1.0),
                                pos2(x(at + 1), top + row_height - 1.0),
                            ),
                            CornerRadius::same(3),
                            Stroke::new(1.0, accent),
                            ui::StrokeKind::Inside,
                        );
                    }
                }
            }
            let y = top + (row_height - galley.size().y) / 2.0;
            painter.galley(pos2(origin.x, y), galley.clone(), look.ink());
            let head = selection.head;
            if head >= start && (head < end || head == end && last_of_line) {
                cursor_drawn = Some(pos2(x(head), top));
            }
            if gutter > 0.0 && index == 0 {
                numbers.push((line, top));
            }
        }

        if let Some(at) = cursor_drawn.filter(|_| focused) {
            let mut left = at.x;
            if !self.preedit.is_empty() {
                let galley = painter.layout_no_wrap(self.preedit.clone(), font.clone(), look.ink());
                let rect = Rect::from_min_size(at, vec2(galley.size().x, row_height));
                painter.rect_filled(rect, 0.0, look.color(look.palette.surface_panel));
                painter.galley(at, galley, look.ink());
                painter.hline(
                    rect.x_range(),
                    rect.bottom() - 2.0,
                    Stroke::new(1.0, accent),
                );
                left = rect.right();
            }
            let since = ui.input(|i| i.time) - self.moved;
            if since < 0.5 || (since % 1.0) < 0.5 {
                painter.rect_filled(
                    Rect::from_min_size(pos2(left - 0.5, at.y + 1.0), vec2(2.0, row_height - 2.0)),
                    1.0,
                    accent,
                );
            }
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(500));
        }

        if gutter > 0.0 {
            let side = Rect::from_min_max(seen.min, pos2(seen.left() + gutter, seen.bottom()));
            painter.rect_filled(side, 0.0, look.color(look.palette.surface_panel));
            for (line, top) in numbers {
                let ink = if line == cursor_line {
                    look.ink()
                } else {
                    look.faint()
                };
                painter.text(
                    pos2(side.right() - 10.0, top + row_height / 2.0),
                    ui::Align2::RIGHT_CENTER,
                    line + 1,
                    font.clone(),
                    ink,
                );
            }
        }
    }
}

nodalix_base::translation_tests!(ES, include_str!("lib.rs"));
