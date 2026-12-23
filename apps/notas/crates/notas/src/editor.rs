//! The editor: Nodalia UI's text field with Markdown drawn as it is written. The signs hide
//! away from the line being written, lists get real bullets and boxes, the first line is the
//! title, boxes are ticked on a click and lists are carried on by Enter.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use nodalix_nui::theme::{Look, ITALIC, STRONG};
use nodalix_nui::ui::text::{LayoutJob, TextFormat};
use nodalix_nui::ui::text_edit::TextEditState;
use nodalix_nui::ui::{
    self, text::CCursor, text::CCursorRange, Color32, FontFamily, FontId, Id, Key, Modifiers,
    Stroke, Ui,
};
use nodalix_nui::widgets;
use notas_core::links::{self, Target};
use notas_core::markdown::{self, Style};
use notas_core::{attach, edit};

use crate::pictures::Pictures;

/// Above this many bytes the styling is left off: typing matters more.
const STYLE_LIMIT: usize = 200_000;
const BODY: f32 = 15.0;
/// A sign that is not shown still has its characters, too small to take room.
const HIDDEN: f32 = 0.1;

/// The style of each character of one line, the later of two winning a property they share.
fn styles(line: &str) -> Vec<Vec<Style>> {
    let mut out: Vec<Vec<Style>> = vec![Vec::new(); line.chars().count()];
    for (from, to, style) in markdown::spans(line) {
        for slot in out.iter_mut().take(to).skip(from) {
            slot.push(style);
        }
    }
    out
}

fn format(styles: &[Style], look: &Look) -> TextFormat {
    let ink = look.ink();
    let faint = ink.gamma_multiply(0.42);
    let mut size = BODY;
    let mut family = FontFamily::Proportional;
    let mut color = ink;
    let mut italics = false;
    let mut strikethrough = Stroke::NONE;
    let mut background = Color32::TRANSPARENT;
    for style in styles {
        match style {
            Style::Heading(level) => {
                size = BODY
                    * match level {
                        1 => 1.75,
                        2 => 1.4,
                        _ => 1.15,
                    };
                family = FontFamily::Name(STRONG.into());
            }
            Style::Bold => family = FontFamily::Name(STRONG.into()),
            Style::Italic => family = FontFamily::Name(ITALIC.into()),
            Style::Code => {
                family = FontFamily::Monospace;
                background = look.color(look.palette.surface_sunken);
            }
            Style::Quote => {
                family = FontFamily::Name(ITALIC.into());
                color = look.quiet();
            }
            Style::Link => color = look.color(look.palette.accent_text),
            Style::Highlight => {
                // A warm marker that keeps the ink readable in light and dark.
                background = Color32::from_rgba_unmultiplied(255, 204, 0, 80);
            }
            Style::Strike => strikethrough = Stroke::new(1.0, ink),
            Style::Done => {
                color = look.faint();
                strikethrough = Stroke::new(1.0, look.faint());
            }
            Style::Mark => {}
        }
    }
    // The signs themselves stay faint whatever surrounds them.
    if styles.contains(&Style::Mark) {
        color = faint;
        italics = false;
        strikethrough = Stroke::NONE;
    }
    let underline = if styles.contains(&Style::Link) && !styles.contains(&Style::Mark) {
        Stroke::new(1.0, color.gamma_multiply(0.45))
    } else {
        Stroke::NONE
    };
    let size = look.size(size);
    TextFormat {
        underline,
        font_id: FontId::new(size, family),
        color,
        italics,
        strikethrough,
        background,
        line_height: Some((size * 1.5).round()),
        ..Default::default()
    }
}

/// What stands in place of a line's signs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sign {
    Box { done: bool },
    Bullet,
    Quote,
}

/// The sign to paint on `line`, and the character it starts at.
pub fn sign(line: &str) -> Option<(usize, Sign)> {
    if let Some((at, done)) = markdown::checkbox(line) {
        return Some((at, Sign::Box { done }));
    }
    let indent = line.chars().take_while(|c| *c == ' ' || *c == '\t').count();
    let mut rest = line.chars().skip(indent);
    match (rest.next(), rest.next()) {
        (Some('-' | '*'), Some(' ')) => Some((indent, Sign::Bullet)),
        (Some('>'), Some(' ')) if indent == 0 => Some((0, Sign::Quote)),
        _ => None,
    }
}

/// How each character of a line is drawn: its styles, and whether it is shown, keeps its room
/// without showing, or takes none.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Shown {
    Yes,
    Blank,
    No,
}

fn shown(line: &str, styles: &[Vec<Style>], revealed: bool) -> Vec<Shown> {
    let mut out = vec![Shown::Yes; styles.len()];
    let sign = sign(line);
    // Lists always look like lists: their signs are drawn, never spelled.
    let spelled = |at: usize| match sign {
        Some((from, Sign::Box { .. })) => (from - 2..from + 3).contains(&at),
        Some((from, Sign::Bullet)) => at == from,
        _ => false,
    };
    for (at, (slot, here)) in out.iter_mut().zip(styles).enumerate() {
        if !here.contains(&Style::Mark) {
            continue;
        }
        *slot = match sign {
            Some((from, Sign::Box { .. })) if spelled(at) && at >= from => Shown::Blank,
            Some((from, Sign::Box { .. })) if spelled(at) && at < from => Shown::No,
            Some((_, Sign::Bullet)) if spelled(at) => Shown::Blank,
            _ if revealed => Shown::Yes,
            Some((_, Sign::Quote)) if at < 2 => Shown::Blank,
            _ => Shown::No,
        };
    }
    out
}

/// The room of the raw text above a picture whose line is being written.
const SPELLED: f32 = 24.0;
/// A picture is not drawn taller than this.
const TALLEST: f32 = 420.0;

/// A line that shows a picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub line: usize,
    pub file: PathBuf,
    /// Its size, once read.
    pub size: Option<[usize; 2]>,
}

impl Frame {
    /// The size it is drawn at in a column `width` wide.
    fn fit(&self, width: f32) -> ui::Vec2 {
        let Some([w, h]) = self.size else {
            return ui::vec2(width.min(320.0), 120.0);
        };
        let (w, h) = (w.max(1) as f32, h.max(1) as f32);
        let scale = (width / w).min(TALLEST / h).min(1.0);
        ui::vec2((w * scale).floor(), (h * scale).floor())
    }
}

/// The text laid out with its Markdown drawn. `revealed` is the line whose signs are shown, and
/// `room` the height each picture line keeps for its picture.
pub fn job(
    text: &str,
    look: &Look,
    revealed: Option<usize>,
    room: &HashMap<usize, f32>,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    let plain = format(&[], look);
    if text.len() > STYLE_LIMIT {
        job.append(text, 0.0, plain);
        return job;
    }
    for (number, line) in text.split('\n').enumerate() {
        if number > 0 {
            job.append("\n", 0.0, plain.clone());
        }
        if let Some(height) = room.get(&number) {
            let mut format = plain.clone();
            format.valign = ui::Align::TOP;
            if revealed == Some(number) {
                format.color = look.faint();
                format.line_height = Some(height + SPELLED);
            } else {
                format.color = Color32::TRANSPARENT;
                format.font_id.size = HIDDEN;
                format.line_height = Some(height + 8.0);
            }
            job.append(line, 0.0, format);
            continue;
        }
        let mut styles = styles(line);
        // The first line names the note, and looks like it.
        let title = number == 0 && sign(line).is_none();
        if title {
            for here in &mut styles {
                here.insert(0, Style::Heading(1));
            }
        }
        let shown = shown(line, &styles, revealed == Some(number));
        let drawn = |at: usize| {
            let mut format = format(&styles[at], look);
            match shown[at] {
                Shown::Yes => {}
                Shown::Blank => format.color = Color32::TRANSPARENT,
                Shown::No => {
                    format.color = Color32::TRANSPARENT;
                    format.background = Color32::TRANSPARENT;
                    format.font_id.size = HIDDEN;
                }
            }
            format
        };
        let mut start = 0;
        let mut from = 0;
        for (count, (at, _)) in line.char_indices().enumerate() {
            if count > start
                && (&styles[count], shown[count] as u8) != (&styles[start], shown[start] as u8)
            {
                job.append(&line[from..at], 0.0, drawn(start));
                from = at;
                start = count;
            }
        }
        if from < line.len() {
            job.append(&line[from..], 0.0, drawn(start));
        }
    }
    job
}

/// Draws the bullets, boxes and quote bars over the characters that keep their room.
fn paint_signs(ui: &Ui, look: &Look, text: &str, galley: &ui::Galley, origin: ui::Pos2) {
    if text.len() > STYLE_LIMIT {
        return;
    }
    let clip = ui.clip_rect();
    let place = |at: usize| {
        galley
            .pos_from_cursor(CCursor::new(at))
            .translate(origin.to_vec2())
    };
    let mut start = 0;
    for line in text.split('\n') {
        let here = start;
        start += line.chars().count() + 1;
        let Some((from, sign)) = sign(line) else {
            continue;
        };
        let left = place(here + from);
        if left.bottom() < clip.top() {
            continue;
        }
        if left.top() > clip.bottom() {
            break;
        }
        match sign {
            Sign::Bullet => {
                let right = place(here + from + 1);
                let middle = ui::pos2((left.left() + right.left()) / 2.0, left.center().y);
                ui.painter()
                    .circle_filled(middle, look.size(2.6), look.quiet());
            }
            Sign::Quote => {
                let bar = ui::Rect::from_min_max(
                    ui::pos2(left.left(), left.top() + 2.0),
                    ui::pos2(left.left() + 3.0, left.bottom() - 2.0),
                );
                ui.painter().rect_filled(bar, 1.5, look.faint());
            }
            Sign::Box { done } => {
                let right = place(here + from + 3);
                let side = look.size(15.0);
                let middle = ui::pos2((left.left() + right.left()) / 2.0, left.center().y);
                let rect = ui::Rect::from_center_size(middle, ui::vec2(side, side));
                let ticked = ui
                    .ctx()
                    .animate_bool_responsive(Id::unique(("box", here)), done);
                let accent = look.color(look.palette.accent_default);
                ui.painter().rect(
                    rect,
                    side * 0.3,
                    accent.gamma_multiply(ticked),
                    Stroke::new(1.5, if done { accent } else { look.faint() }),
                    ui::StrokeKind::Inside,
                );
                if ticked > 0.0 {
                    let at = |x: f32, y: f32| rect.min + ui::vec2(x, y) * side;
                    ui.painter().add(ui::Shape::line(
                        vec![at(0.25, 0.53), at(0.43, 0.70), at(0.76, 0.33)],
                        Stroke::new(
                            1.8,
                            look.color(look.palette.text_on_accent)
                                .gamma_multiply(ticked),
                        ),
                    ));
                }
            }
        }
    }
}

/// The job of the text as it was last drawn: laying out is asked for on every frame, and the
/// text changes on few of them.
#[derive(Default)]
struct Cache {
    text: String,
    dark: bool,
    scale: f32,
    revealed: Option<usize>,
    frames: Vec<Frame>,
    width: f32,
    job: Option<LayoutJob>,
}

/// What surrounds the text of a note.
pub struct Around<'a> {
    /// The least height the field takes.
    pub height: f32,
    /// The names links can point to.
    pub names: &'a [String],
    /// The folder the note is in, where its pictures are looked for.
    pub dir: &'a Path,
}

/// The text as it has just been drawn.
struct Laid<'a> {
    galley: &'a ui::Galley,
    origin: ui::Pos2,
    revealed: Option<usize>,
}

/// The editor of one note.
#[derive(Default)]
pub struct Editor {
    cache: Cache,
    /// The completion of a link being typed: the line chosen in the list, the link it was
    /// dismissed for, and where the list is on screen.
    pick: usize,
    dismissed: Option<usize>,
    list: Option<ui::Rect>,
    /// The press now held began on a link that was drawn as one.
    pressed_rendered: bool,
    pub pictures: Pictures,
}

/// What happened in the editor this frame.
#[derive(Default)]
pub struct Edited {
    pub changed: bool,
    pub lost_focus: bool,
    /// A link that was clicked.
    pub follow: Option<Target>,
    /// A picture pasted from the clipboard.
    pub pasted: Option<Arc<ui::ColorImage>>,
}

/// The list of names to draw under a link being typed, from character `start` to `cursor`.
struct Offered<'a> {
    start: usize,
    cursor: usize,
    names: Vec<&'a str>,
}

/// The names offered while a link is typed, at most.
const OFFERED: usize = 6;

/// The names that hold what has been typed, those that start with it first.
fn matching<'a>(names: &'a [String], typed: &str) -> Vec<&'a str> {
    let typed = typed.to_lowercase();
    let mut found: Vec<(bool, &str)> = names
        .iter()
        .filter_map(|name| {
            let folded = name.to_lowercase();
            folded
                .contains(&typed)
                .then(|| (!folded.starts_with(&typed), name.as_str()))
        })
        .collect();
    found.sort_by_key(|(later, _)| *later);
    found.into_iter().map(|(_, n)| n).take(OFFERED).collect()
}

/// The link under `pos`, if the pointer is on its words.
fn link_under(
    text: &str,
    galley: &ui::Galley,
    origin: ui::Pos2,
    pos: ui::Pos2,
) -> Option<(usize, Target)> {
    let at = galley.cursor_from_pos(pos - origin).index.0;
    // Past the end of a row the nearest character is not under the pointer.
    let here = galley
        .pos_from_cursor(CCursor::new(at))
        .translate(origin.to_vec2());
    if pos.y < here.top() || pos.y > here.bottom() || (pos.x - here.left()).abs() > 40.0 {
        return None;
    }
    let line = edit::line_of(text, at);
    let start: usize = text
        .split_inclusive('\n')
        .take(line)
        .map(|l| l.chars().count())
        .sum();
    let words = text.split('\n').nth(line)?;
    links::at(words, at - start).map(|target| (line, target))
}

fn selection(ui: &Ui, id: Id) -> Option<(usize, usize)> {
    let range = TextEditState::load(ui.ctx(), id)?.cursor.char_range()?;
    let [a, b] = range.sorted_cursors();
    Some((a.index.0, b.index.0))
}

/// Where the cursor of the editor `id` is, if it has been anywhere.
pub fn cursor(ctx: &ui::Context, id: Id) -> Option<usize> {
    let range = TextEditState::load(ctx, id)?.cursor.char_range()?;
    Some(range.primary.index.0)
}

/// Puts the cursor at character `at`.
pub fn place(ctx: &ui::Context, id: Id, at: usize) {
    let mut state = TextEditState::load(ctx, id).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(CCursorRange::one(CCursor::new(at))));
    state.store(ctx, id);
}

/// Places the cursor, or a selection, and keeps the keyboard in the editor.
pub fn select(ui: &Ui, id: Id, a: usize, b: usize) {
    let mut state = TextEditState::load(ui.ctx(), id).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(CCursorRange::two(CCursor::new(a), CCursor::new(b))));
    state.store(ui.ctx(), id);
    ui.memory_mut(|m| m.request_focus(id));
}

/// Drops what the field remembered of a note that is no longer open: its undo history would
/// otherwise be kept until the app ends.
pub fn forget(ctx: &ui::Context, id: Id) {
    ctx.data_mut(|d| d.remove::<TextEditState>(id));
}

/// A change the keyboard asked for.
#[derive(Clone, Copy)]
pub enum Command {
    Checklist,
    Bold,
    Italic,
}

/// Does `command` at the cursor of the editor `id`.
pub fn apply(ui: &Ui, id: Id, text: &mut String, command: Command) {
    let (a, b) = selection(ui, id).unwrap_or_else(|| {
        let end = text.chars().count();
        (end, end)
    });
    let (new, a, b) = match command {
        Command::Checklist => {
            let (new, cursor) = edit::checklist(text, b);
            (new, cursor, cursor)
        }
        Command::Bold => edit::wrap(text, a, b, "**"),
        Command::Italic => edit::wrap(text, a, b, "*"),
    };
    *text = new;
    select(ui, id, a, b);
}

impl Editor {
    /// The names to offer for the link being typed, and where it starts. Takes the keys that
    /// move through the list and choose from it.
    fn completion<'a>(
        &mut self,
        ui: &Ui,
        id: Id,
        text: &mut String,
        names: &'a [String],
    ) -> (Option<Offered<'a>>, bool) {
        let pointed = self
            .list
            .zip(ui.input(|i| i.pointer.interact_pos()))
            .is_some_and(|(list, pos)| list.contains(pos));
        let typing = (ui.memory(|m| m.has_focus(id)) || pointed)
            .then(|| selection(ui, id))
            .flatten()
            .filter(|(a, b)| a == b)
            .and_then(|(_, cursor)| Some((cursor, links::typing(text, cursor)?)));
        let Some((cursor, (start, typed))) = typing else {
            self.dismissed = None;
            return (None, false);
        };
        let found = matching(names, &typed);
        if found.is_empty() || self.dismissed == Some(start) {
            return (None, false);
        }
        self.pick = self.pick.min(found.len() - 1);
        let mut chosen = false;
        ui.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                self.pick = (self.pick + 1) % found.len();
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                self.pick = (self.pick + found.len() - 1) % found.len();
            }
            chosen = i.consume_key(Modifiers::NONE, Key::Enter)
                || i.consume_key(Modifiers::NONE, Key::Tab);
            if i.consume_key(Modifiers::NONE, Key::Escape) {
                self.dismissed = Some(start);
            }
        });
        if self.dismissed == Some(start) {
            return (None, false);
        }
        if chosen {
            let (new, at) = links::complete(text, start, cursor, found[self.pick]);
            *text = new;
            select(ui, id, at, at);
            return (None, true);
        }
        let offered = Offered {
            start,
            cursor,
            names: found,
        };
        (Some(offered), false)
    }

    /// Draws the list of names under the link being typed.
    fn offer(
        &mut self,
        ui: &Ui,
        look: &Look,
        id: Id,
        text: &mut String,
        at: ui::Pos2,
        offered: Offered,
    ) -> bool {
        let Offered {
            start,
            cursor,
            names,
        } = offered;
        let mut chosen = None;
        let area = ui::Area::new(id.with("links"))
            .order(ui::Order::Foreground)
            .fixed_pos(at)
            .constrain(true)
            .show(ui.ctx(), |ui| {
                ui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(look.size(240.0));
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (row, name) in names.iter().enumerate() {
                        let picked = row == self.pick;
                        if widgets::row(ui, look, "note", name, "", picked).clicked() {
                            chosen = Some(row);
                        }
                    }
                });
            });
        self.list = Some(area.response.rect);
        let Some(name) = chosen.and_then(|row| names.get(row)) else {
            return false;
        };
        let (new, at) = links::complete(text, start, cursor, name);
        *text = new;
        select(ui, id, at, at);
        true
    }

    /// The pictures of `text`, a note in `dir`.
    fn frames(&mut self, ctx: &ui::Context, text: &str, dir: &Path) -> Vec<Frame> {
        self.pictures.receive(ctx);
        if text.len() > STYLE_LIMIT || !text.contains("![") {
            return Vec::new();
        }
        text.split('\n')
            .enumerate()
            .filter_map(|(line, words)| {
                let file = attach::file(dir, attach::picture(words)?)?;
                let size = match self.pictures.get(ctx, &file) {
                    Ok(texture) => Some(texture.size()),
                    Err(true) => None,
                    // A picture that cannot be shown stays as the text it is.
                    Err(false) => return None,
                };
                Some(Frame { line, file, size })
            })
            .collect()
    }

    fn paint_pictures(&mut self, ui: &Ui, look: &Look, frames: &[Frame], text: &str, laid: Laid) {
        let Laid {
            galley,
            origin,
            revealed,
        } = laid;
        let mut start = 0;
        let mut lines = text.split('\n').enumerate();
        for frame in frames {
            // The character each picture's line starts at.
            for (number, words) in lines.by_ref() {
                if number == frame.line {
                    break;
                }
                start += words.chars().count() + 1;
            }
            let here = galley
                .pos_from_cursor(CCursor::new(start))
                .translate(origin.to_vec2());
            let below = if revealed == Some(frame.line) {
                SPELLED
            } else {
                4.0
            };
            let size = frame.fit(galley.job.wrap.max_width);
            let rect = ui::Rect::from_min_size(ui::pos2(origin.x, here.top() + below), size);
            start += text
                .split('\n')
                .nth(frame.line)
                .map_or(0, |l| l.chars().count())
                + 1;
            if !ui.is_rect_visible(rect) {
                continue;
            }
            match self.pictures.get(ui.ctx(), &frame.file) {
                Ok(texture) => {
                    ui::Image::new((texture.id(), size))
                        .corner_radius(10)
                        .paint_at(ui, rect);
                }
                Err(_) => {
                    let fill = look.color(look.palette.surface_sunken);
                    ui.painter().rect_filled(rect, 10.0, fill);
                }
            }
        }
    }

    /// Draws the text of the note `id` and takes what is typed.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        id: Id,
        text: &mut String,
        around: Around,
    ) -> Edited {
        let Around { height, names, dir } = around;
        let mut edited = Edited::default();
        if ui.memory(|m| m.has_focus(id)) {
            ui.input_mut(|i| {
                i.events.retain(|event| match event {
                    ui::Event::PasteImage(image) => {
                        edited.pasted = Some(image.clone());
                        false
                    }
                    _ => true,
                });
            });
        }
        // The list of names takes its keys before anything else sees them.
        let (offered, completed) = self.completion(ui, id, text, names);
        edited.changed |= completed;
        // Enter at the end of a list item is read before the field sees it.
        let focused = ui.memory(|m| m.has_focus(id));
        let mut scroll_to_cursor = false;
        if focused {
            if let Some((a, b)) = selection(ui, id).filter(|(a, b)| a == b) {
                if let Some((new, cursor)) = edit::enter(text, b.max(a)) {
                    if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                        *text = new;
                        select(ui, id, cursor, cursor);
                        edited.changed = true;
                        scroll_to_cursor = true;
                    }
                }
            }
        }
        // The line being written shows its signs.
        let written = |ui: &Ui, text: &str| {
            ui.memory(|m| m.has_focus(id))
                .then(|| TextEditState::load(ui.ctx(), id)?.cursor.char_range())
                .flatten()
                .map(|range| edit::line_of(text, range.primary.index.0))
        };
        let revealed = written(ui, text);
        let frames = self.frames(ui.ctx(), text, dir);
        let cache = &mut self.cache;
        let dark = look.mode.is_dark();
        let scale = look.system.text_scale;
        let mut layouter = |ui: &Ui, buffer: &dyn ui::TextBuffer, width: f32| {
            let text = buffer.as_str();
            if cache.job.is_none()
                || cache.dark != dark
                || cache.scale != scale
                || cache.revealed != revealed
                || cache.width != width
                || cache.frames != frames
                || cache.text != text
            {
                *cache = Cache {
                    text: text.to_string(),
                    dark,
                    scale,
                    revealed,
                    width,
                    frames: frames.clone(),
                    job: Some(job(
                        text,
                        look,
                        revealed,
                        &frames.iter().map(|f| (f.line, f.fit(width).y)).collect(),
                    )),
                };
            }
            let mut job = cache.job.clone().unwrap_or_default();
            job.wrap.max_width = width;
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let output = ui::TextEdit::multiline(text)
            .id(id)
            .frame(ui::Frame::NONE)
            .margin(ui::Margin::ZERO)
            .desired_width(f32::INFINITY)
            .min_size(ui::vec2(0.0, height))
            .lock_focus(true)
            .layouter(&mut layouter)
            .show(ui);
        edited.changed |= output.response.changed();
        edited.lost_focus = output.response.lost_focus();

        paint_signs(ui, look, text, &output.galley, output.galley_pos);
        // Typing may have moved the lines since the frames were found; the next frame finds them.
        if !output.response.changed() {
            let laid = Laid {
                galley: &output.galley,
                origin: output.galley_pos,
                revealed,
            };
            self.paint_pictures(ui, look, &frames, text, laid);
        }
        if written(ui, text) != revealed {
            ui.ctx().request_repaint();
        }

        // A click on a link follows it, unless its line is being written: Ctrl+click always does.
        let under = output
            .response
            .interact_pointer_pos()
            .or_else(|| output.response.hover_pos())
            .and_then(|pos| link_under(text, &output.galley, output.galley_pos, pos));
        // Pressing on a link puts the cursor on its line, so what counts is how the line
        // looked when the press began.
        if ui.input(|i| i.pointer.primary_pressed()) {
            self.pressed_rendered = under
                .as_ref()
                .is_some_and(|(line, _)| revealed != Some(*line));
        }
        if let Some((line, target)) = under {
            let command = ui.input(|i| i.modifiers.command);
            if revealed != Some(line) || command {
                ui.ctx().set_cursor_icon(ui::CursorIcon::PointingHand);
            }
            if output.response.clicked() && (self.pressed_rendered || command) {
                edited.follow = Some(target);
            }
        }
        match offered {
            Some(offered) => {
                let below = output
                    .galley
                    .pos_from_cursor(CCursor::new(offered.start))
                    .translate(output.galley_pos.to_vec2());
                edited.changed |= self.offer(
                    ui,
                    look,
                    id,
                    text,
                    below.left_bottom() + ui::vec2(-8.0, 4.0),
                    offered,
                );
            }
            None => self.list = None,
        }

        // A click on a box ticks it.
        let over_box = output
            .response
            .interact_pointer_pos()
            .or_else(|| output.response.hover_pos())
            .map(|pos| output.galley.cursor_from_pos(pos - output.galley_pos))
            .and_then(|cursor| {
                let at = cursor.index.0;
                let line = edit::line_of(text, at);
                let column = at
                    - text
                        .split_inclusive('\n')
                        .take(line)
                        .map(|l| l.chars().count())
                        .sum::<usize>();
                edit::box_at(text, line, column).then_some(line)
            });
        if let Some(line) = over_box {
            ui.ctx().set_cursor_icon(ui::CursorIcon::PointingHand);
            if output.response.clicked() {
                if let Some(new) = edit::toggle_box(text, line) {
                    *text = new;
                    edited.changed = true;
                }
            }
        }
        if scroll_to_cursor {
            if let Some((_, b)) = selection(ui, id) {
                let cursor = output
                    .galley
                    .pos_from_cursor(CCursor::new(b))
                    .translate(output.galley_pos.to_vec2());
                ui.scroll_to_rect(cursor.expand(24.0), None);
            }
        }
        ui.ctx()
            .accesskit_node_builder(id, |node| node.set_label(crate::i18n::tr("Note")));
        context_menu(&output.response, id);
        edited
    }
}

/// Copy and paste for the pointer, as every text field of the desktop has.
fn context_menu(response: &ui::Response, id: Id) {
    response.context_menu(|ui| {
        let send = |ui: &mut Ui, command| {
            ui.ctx().memory_mut(|m| m.request_focus(id));
            ui.ctx().send_viewport_cmd(command);
            ui.close();
        };
        if ui.button(crate::i18n::tr("Cut")).clicked() {
            send(ui, ui::ViewportCommand::RequestCut);
        }
        if ui.button(crate::i18n::tr("Copy")).clicked() {
            send(ui, ui::ViewportCommand::RequestCopy);
        }
        if ui.button(crate::i18n::tr("Paste")).clicked() {
            send(ui, ui::ViewportCommand::RequestPaste);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodalix_nui::ndl::{Accent, Mode};

    fn look() -> Look {
        Look {
            mode: Mode::Light,
            palette: Mode::Light.palette_with(Accent::Nodalix),
            system: Default::default(),
        }
    }

    fn sections(text: &str) -> Vec<(String, f32, bool)> {
        let job = job(text, &look(), None, &HashMap::new());
        job.sections
            .iter()
            .map(|s| {
                let part = job.text[s.byte_range.start.0..s.byte_range.end.0].to_string();
                let strong = s.format.font_id.family == FontFamily::Name(STRONG.into());
                (part, s.format.font_id.size, strong)
            })
            .collect()
    }

    #[test]
    fn the_job_holds_the_whole_text_whatever_is_in_it() {
        for text in [
            "",
            "\n",
            "# Título\n\nñ **negrita** y *cursiva* `código`\n- [x] hecho\n> cita\n",
            "**",
            "a\n\n\nb",
        ] {
            assert_eq!(job(text, &look(), None, &HashMap::new()).text, text);
            assert_eq!(job(text, &look(), Some(0), &HashMap::new()).text, text);
        }
    }

    #[test]
    fn signs_take_no_room_away_from_the_line_being_written() {
        let text = "a\n**b** c\n- [x] d\n> e";
        let size = |line: Option<usize>, part: &str| {
            let job = job(text, &look(), line, &HashMap::new());
            job.sections
                .iter()
                .find(|s| job.text[s.byte_range.start.0..s.byte_range.end.0] == *part)
                .map(|s| (s.format.font_id.size, s.format.color.a() > 0))
                .expect("the part")
        };
        assert_eq!(size(None, "**"), (HIDDEN, false));
        assert_eq!(size(Some(1), "**"), (BODY, true));
        // A list's box keeps its room, to be painted over.
        assert_eq!(
            size(Some(2), "[ ]".replace(' ', "x").as_str()),
            (BODY, false)
        );
        assert_eq!(size(None, "> "), (BODY, false));
        assert_eq!(sign("  - [ ] x"), Some((4, Sign::Box { done: false })));
        assert_eq!(sign("- x"), Some((0, Sign::Bullet)));
        assert_eq!(sign("-x"), None);
    }

    #[test]
    fn the_first_line_is_the_title() {
        let parts = sections("Uno\ndos");
        let title = parts.iter().find(|p| p.0 == "Uno").expect("the title");
        assert!(title.1 > BODY && title.2);
    }

    #[test]
    fn headings_are_larger_and_bold_is_strong() {
        let parts = sections("# Uno\n**dos** tres");
        let heading = parts.iter().find(|p| p.0 == "Uno").expect("the heading");
        assert!(heading.1 > BODY && heading.2);
        let bold = parts.iter().find(|p| p.0 == "dos").expect("the bold");
        assert!(bold.1 == BODY && bold.2);
        let rest = parts.iter().find(|p| p.0 == " tres").expect("the rest");
        assert!(!rest.2);
    }
}
