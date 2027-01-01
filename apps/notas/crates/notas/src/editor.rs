//! The editor: Nodalia UI's text field with Markdown drawn as it is written. The signs hide
//! away from the line being written, lists get real bullets and boxes, the first line is the
//! title, boxes are ticked on a click and lists are carried on by Enter.

use std::collections::{HashMap, HashSet};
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
use notas_core::slash::{self, Block};
use notas_core::{attach, edit, ink, table};

use crate::drawing::{self, Board};
use crate::pictures::Pictures;
use crate::tables::{self, Grid};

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
    /// It is drawn on here.
    pub drawing: bool,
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
        // A drawing keeps the width of the column while it grows downwards.
        let tallest = if self.drawing { f32::INFINITY } else { TALLEST };
        let scale = (width / w).min(tallest / h).min(1.0);
        ui::vec2((w * scale).floor(), (h * scale).floor())
    }
}

/// The room a line keeps for what is painted over it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Room {
    /// A picture of this height, under the line's own text when it is being written.
    Picture(f32),
    /// A row of a table.
    Row(f32),
}

/// Appends one line with its Markdown drawn; `lead` is a style the whole line has besides.
pub fn append_line(
    job: &mut LayoutJob,
    line: &str,
    look: &Look,
    lead: Option<Style>,
    revealed: bool,
) {
    let mut styles = styles(line);
    if let Some(lead) = lead {
        for here in &mut styles {
            here.insert(0, lead);
        }
    }
    let shown = shown(line, &styles, revealed);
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

/// The text laid out with its Markdown drawn. `revealed` is the line whose signs are shown, and
/// `room` what the lines with pictures and tables keep.
pub fn job(
    text: &str,
    look: &Look,
    revealed: Option<usize>,
    room: &HashMap<usize, Room>,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    let plain = format(&[], look);
    if text.len() > STYLE_LIMIT {
        job.append(text, 0.0, plain);
        return job;
    }
    // A table being written is shown as it is, in a face that keeps its columns.
    let spelled: HashSet<usize> = if text.contains('|') {
        table::tables(text)
            .iter()
            .flat_map(|t| t.from..t.to)
            .collect()
    } else {
        HashSet::new()
    };
    let mut hidden = plain.clone();
    hidden.color = Color32::TRANSPARENT;
    hidden.font_id.size = HIDDEN;
    hidden.valign = ui::Align::TOP;
    let code = markdown::fenced(text);
    let mut block = format(&[Style::Code], look);
    block.line_height = plain.line_height;
    for (number, line) in text.split('\n').enumerate() {
        if number > 0 {
            job.append("\n", 0.0, plain.clone());
        }
        match room.get(&number) {
            _ if code.contains(&number) => job.append(line, 0.0, block.clone()),
            Some(Room::Row(height)) => {
                let mut format = hidden.clone();
                format.line_height = Some(*height);
                job.append(line, 0.0, format);
            }
            Some(Room::Picture(height)) => {
                let mut format = hidden.clone();
                if revealed == Some(number) {
                    format = plain.clone();
                    format.valign = ui::Align::TOP;
                    format.color = look.faint();
                    format.line_height = Some(height + SPELLED);
                } else {
                    format.line_height = Some(height + 8.0);
                }
                job.append(line, 0.0, format);
            }
            None if spelled.contains(&number) => {
                let mut format = plain.clone();
                format.font_id = FontId::new(look.size(BODY - 1.0), FontFamily::Monospace);
                job.append(line, 0.0, format);
            }
            None => {
                // The first line names the note, and looks like it.
                let title = (number == 0 && sign(line).is_none()).then_some(
                    // A line that already says its size keeps it.
                    if line.starts_with('#') {
                        Style::Bold
                    } else {
                        Style::Heading(1)
                    },
                );
                append_line(&mut job, line, look, title, revealed == Some(number));
            }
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
    let code = markdown::fenced(text);
    let mut start = 0;
    for (number, line) in text.split('\n').enumerate() {
        let here = start;
        start += line.chars().count() + 1;
        let Some((from, sign)) = sign(line).filter(|_| !code.contains(&number)) else {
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
    room: HashMap<usize, Room>,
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
    /// The line and column of the table cell a press began on.
    pressed_cell: Option<(usize, usize)>,
    pub pictures: Pictures,
    pub board: Board,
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
    /// A block chosen with `/` that the app makes: a picture or a drawing.
    pub wanted: Option<Block>,
}

/// What can be chosen in the list under what is being typed.
#[derive(Clone, Copy)]
enum Choice<'a> {
    /// A note, for a `[[` link.
    Note(&'a str),
    /// A kind of block, for `/`.
    Block(Block),
}

impl<'a> Choice<'a> {
    fn icon(self) -> &'static str {
        match self {
            Self::Note(_) => "note",
            Self::Block(block) => match block {
                Block::Title | Block::Heading | Block::Subheading => "heading",
                Block::Bullets => "list",
                Block::Numbered => "list-numbers",
                Block::Checklist => "check-square",
                Block::Quote => "quote",
                Block::Code => "code",
                Block::Table => "table",
                Block::Picture => "image",
                Block::Drawing => "pen",
                Block::Link => "link",
            },
        }
    }

    fn label(self) -> &'a str {
        match self {
            Self::Note(name) => name,
            Self::Block(block) => block_name(block).0,
        }
    }
}

/// A block's name in the language shown, and in English: what is typed may be either.
fn block_name(block: Block) -> (&'static str, &'static str) {
    let english = slash::BLOCKS
        .iter()
        .find(|(b, _)| *b == block)
        .map_or("", |(_, name)| name);
    (crate::i18n::tr(english), english)
}

/// The list to draw under what is being typed, from character `start` to `cursor`.
struct Offered<'a> {
    start: usize,
    cursor: usize,
    rows: Vec<Choice<'a>>,
}

/// The names offered while a link is typed, at most.
const OFFERED: usize = 6;

/// The blocks whose name, in either language, holds what was typed after `/`, those that start
/// with it first.
fn blocks(typed: &str) -> Vec<Choice<'static>> {
    let fold = |text: &str| {
        text.to_lowercase()
            .replace('á', "a")
            .replace('é', "e")
            .replace('í', "i")
            .replace('ó', "o")
            .replace('ú', "u")
    };
    let typed = fold(typed);
    let mut found: Vec<(bool, Block)> = slash::BLOCKS
        .iter()
        .filter_map(|(block, _)| {
            let (shown, english) = block_name(*block);
            let (shown, english) = (fold(shown), fold(english));
            (shown.contains(&typed) || english.contains(&typed)).then(|| {
                let starts = shown.starts_with(&typed) || english.starts_with(&typed);
                (!starts, *block)
            })
        })
        .collect();
    found.sort_by_key(|(later, _)| *later);
    found
        .into_iter()
        .map(|(_, block)| Choice::Block(block))
        .collect()
}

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
    link_at(text, at)
}

/// The link at character `at` of the note, with its line. A code block has none.
fn link_at(text: &str, at: usize) -> Option<(usize, Target)> {
    let line = edit::line_of(text, at);
    if markdown::fenced(text).contains(&line) {
        return None;
    }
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
    mark(ctx, id, at, at);
}

/// Places a selection the next time the field is drawn.
pub fn mark(ctx: &ui::Context, id: Id, a: usize, b: usize) {
    let mut state = TextEditState::load(ctx, id).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(CCursorRange::two(CCursor::new(a), CCursor::new(b))));
    state.store(ctx, id);
}

/// Places the cursor, or a selection, and keeps the keyboard in the editor.
pub fn select(ui: &Ui, id: Id, a: usize, b: usize) {
    mark(ui.ctx(), id, a, b);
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

/// What choosing from the list did: the text changed, and maybe the app has a block to make.
struct Chosen {
    wanted: Option<Block>,
}

/// Writes the choice where `[[` or `/` was typed, and leaves the cursor where writing goes on.
fn choose(
    ui: &Ui,
    id: Id,
    text: &mut String,
    start: usize,
    cursor: usize,
    choice: Choice,
) -> Chosen {
    let mut wanted = None;
    let (a, b) = match choice {
        Choice::Note(name) => {
            let (new, at) = links::complete(text, start, cursor, name);
            *text = new;
            (at, at)
        }
        Choice::Block(block) => {
            let headings = [crate::i18n::tr("Column 1"), crate::i18n::tr("Column 2")];
            let done = slash::apply(text, start, cursor, block, &headings);
            *text = done.text;
            if matches!(block, Block::Picture | Block::Drawing) {
                wanted = Some(block);
            }
            done.select
        }
    };
    select(ui, id, a, b);
    Chosen { wanted }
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
    /// The list to offer for what is being typed (a `[[` link or a `/` block) and where it
    /// starts. Takes the keys that move through the list and choose from it. The second value is
    /// what choosing did to the text.
    fn completion<'a>(
        &mut self,
        ui: &Ui,
        id: Id,
        text: &mut String,
        names: &'a [String],
    ) -> (Option<Offered<'a>>, Option<Chosen>) {
        let pointed = self
            .list
            .zip(ui.input(|i| i.pointer.interact_pos()))
            .is_some_and(|(list, pos)| list.contains(pos));
        let typing = (ui.memory(|m| m.has_focus(id)) || pointed)
            .then(|| selection(ui, id))
            .flatten()
            .filter(|(a, b)| a == b)
            // Code is written as it is: nothing is offered there.
            .filter(|(_, cursor)| !markdown::fenced(text).contains(&edit::line_of(text, *cursor)))
            .and_then(|(_, cursor)| {
                if let Some((start, typed)) = links::typing(text, cursor) {
                    let names = matching(names, &typed).into_iter().map(Choice::Note);
                    return Some((cursor, start, names.collect::<Vec<_>>()));
                }
                let (start, typed) = slash::typing(text, cursor)?;
                Some((cursor, start, blocks(&typed)))
            });
        let Some((cursor, start, rows)) = typing else {
            self.dismissed = None;
            return (None, None);
        };
        if rows.is_empty() || self.dismissed == Some(start) {
            return (None, None);
        }
        self.pick = self.pick.min(rows.len() - 1);
        let mut chosen = false;
        ui.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                self.pick = (self.pick + 1) % rows.len();
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                self.pick = (self.pick + rows.len() - 1) % rows.len();
            }
            chosen = i.consume_key(Modifiers::NONE, Key::Enter)
                || i.consume_key(Modifiers::NONE, Key::Tab);
            if i.consume_key(Modifiers::NONE, Key::Escape) {
                self.dismissed = Some(start);
            }
        });
        if self.dismissed == Some(start) {
            return (None, None);
        }
        if chosen {
            let done = choose(ui, id, text, start, cursor, rows[self.pick]);
            self.pick = 0;
            return (None, Some(done));
        }
        let offered = Offered {
            start,
            cursor,
            rows,
        };
        (Some(offered), None)
    }

    /// Draws the list under what is being typed.
    fn offer(
        &mut self,
        ui: &Ui,
        look: &Look,
        id: Id,
        text: &mut String,
        at: ui::Pos2,
        offered: Offered,
    ) -> Option<Chosen> {
        let Offered {
            start,
            cursor,
            rows,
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
                    for (row, choice) in rows.iter().enumerate() {
                        let picked = row == self.pick;
                        let shown =
                            widgets::row(ui, look, choice.icon(), choice.label(), "", picked);
                        if shown.clicked() {
                            chosen = Some(row);
                        }
                    }
                });
            });
        self.list = Some(area.response.rect);
        let choice = *chosen.and_then(|row| rows.get(row))?;
        Some(choose(ui, id, text, start, cursor, choice))
    }

    /// The pictures of `text`, a note in `dir`.
    fn frames(&mut self, ctx: &ui::Context, text: &str, dir: &Path) -> Vec<Frame> {
        self.pictures.receive(ctx);
        if text.len() > STYLE_LIMIT || !text.contains("![") {
            return Vec::new();
        }
        let code = markdown::fenced(text);
        text.split('\n')
            .enumerate()
            .filter(|(line, _)| !code.contains(line))
            .filter_map(|(line, words)| {
                let file = attach::file(dir, attach::picture(words)?)?;
                let drawing = file
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("svg"));
                let size = if drawing {
                    // Only drawings made here; other SVG files stay as text.
                    let height = self.board.get(&file)?.height;
                    Some([ink::WIDTH as usize, height as usize])
                } else {
                    match self.pictures.get(ctx, &file) {
                        Ok(texture) => Some(texture.size()),
                        Err(true) => None,
                        // A picture that cannot be shown stays as the text it is.
                        Err(false) => return None,
                    }
                };
                Some(Frame {
                    line,
                    file,
                    drawing,
                    size,
                })
            })
            .collect()
    }

    fn paint_pictures(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        frames: &[Frame],
        text: &str,
        laid: Laid,
        id: Id,
    ) {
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
            if frame.drawing {
                let board = id.with(("drawing", &frame.file));
                if self.board.show(ui, look, board, &frame.file, rect) {
                    // The keyboard leaves the text while one draws.
                    ui.memory_mut(|m| m.surrender_focus(id));
                }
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
        // Going back to the text ends the drawing.
        if ui.memory(|m| m.has_focus(id)) {
            self.board.done();
        }
        self.board.keys(ui);
        // The list of names takes its keys before anything else sees them.
        let (offered, done) = self.completion(ui, id, text, names);
        if let Some(done) = done {
            edited.changed = true;
            edited.wanted = done.wanted;
        }
        // Enter at the end of a list item is read before the field sees it.
        let focused = ui.memory(|m| m.has_focus(id));
        let mut scroll_to_cursor = false;
        if focused && table_keys(ui, id, text) {
            edited.changed = true;
            scroll_to_cursor = true;
        }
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
        let width = ui.available_width();
        let frames = self.frames(ui.ctx(), text, dir);
        self.board
            .keep_only(|path| frames.iter().any(|f| f.file == path));
        let mut grids = tables::grids(ui, look, text, width, revealed);
        let room: HashMap<usize, Room> = frames
            .iter()
            .map(|f| {
                // The one being drawn on keeps room for its pens too.
                let tools = if self.board.is_editing(&f.file) {
                    drawing::BAR
                } else {
                    0.0
                };
                (f.line, Room::Picture(f.fit(width).y + tools))
            })
            .chain(
                grids
                    .iter()
                    .flat_map(Grid::room)
                    .map(|(line, height)| (line, Room::Row(height))),
            )
            .collect();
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
                || cache.room != room
                || cache.text != text
            {
                *cache = Cache {
                    text: text.to_string(),
                    dark,
                    scale,
                    revealed,
                    width,
                    room: room.clone(),
                    job: Some(job(text, look, revealed, &room)),
                };
            }
            let mut job = cache.job.clone().unwrap_or_default();
            job.wrap.max_width = width;
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let output = ui::TextEdit::multiline(text)
            .hint_text(crate::i18n::tr("Write, or type / to add a block"))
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
            self.paint_pictures(ui, look, &frames, text, laid, id);
            for grid in &mut grids {
                grid.paint(ui, look, output.galley_pos.x, |line| {
                    let start = CCursor::new(line_start(text, line));
                    output.galley_pos.y + output.galley.pos_from_cursor(start).top()
                });
            }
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
                let at = below.left_bottom() + ui::vec2(-8.0, 4.0);
                if let Some(done) = self.offer(ui, look, id, text, at, offered) {
                    edited.changed = true;
                    edited.wanted = done.wanted;
                }
            }
            None => self.list = None,
        }

        // A click on a cell of a table brings the table back with the cursor in that cell. The
        // press already brings it back, so the cell is the one that was there as it began.
        if ui.input(|i| i.pointer.primary_pressed()) {
            self.pressed_cell = output.response.interact_pointer_pos().and_then(|pos| {
                grids.iter().find_map(|g| {
                    let (row, column) = g.cell_at(pos)?;
                    Some((table::line_of_row(&g.table, row), column))
                })
            });
        }
        if output.response.clicked() {
            if let Some((line, column)) = self.pressed_cell.take() {
                if let Some(words) = text.split('\n').nth(line) {
                    let at = line_start(text, line) + table::cell_end(words, column);
                    place(ui.ctx(), id, at);
                    ui.ctx().request_repaint();
                }
            }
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

/// The character line `number` starts at.
fn line_start(text: &str, number: usize) -> usize {
    text.split_inclusive('\n')
        .take(number)
        .map(|l| l.chars().count())
        .sum()
}

/// Tab and Enter inside a table move through its cells and add its rows. `true` when the text
/// changed.
fn table_keys(ui: &Ui, id: Id, text: &mut String) -> bool {
    if !text.contains('|') {
        return false;
    }
    let Some(cursor) = cursor(ui.ctx(), id) else {
        return false;
    };
    for (modifiers, back) in [(Modifiers::SHIFT, true), (Modifiers::NONE, false)] {
        if let Some((new, a, b)) = table::step(text, cursor, back) {
            if ui.input_mut(|i| i.consume_key(modifiers, Key::Tab)) {
                *text = new;
                select(ui, id, a, b);
                return true;
            }
        }
    }
    if let Some((new, at)) = table::enter(text, cursor) {
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
            *text = new;
            select(ui, id, at, at);
            return true;
        }
    }
    false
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

    #[test]
    fn a_link_written_in_a_code_block_is_not_followed() {
        let text = "[[Out]]\n```\n[[In]]\n```";
        assert!(link_at(text, 3).is_some());
        assert_eq!(link_at(text, 15), None);
    }

    #[test]
    fn markdown_inside_a_code_block_is_only_text() {
        let text = "Name\n```\n# not a heading **nor bold**\n- [ ] no box\n```";
        let job = job(text, &look(), None, &HashMap::new());
        let from = text.find("```").unwrap();
        for section in job.sections.iter() {
            if section.byte_range.start.0 >= from && section.byte_range.end.0 > from + 3 {
                let part = &job.text[section.byte_range.start.0..section.byte_range.end.0];
                if part == "\n" {
                    continue;
                }
                assert_eq!(
                    section.format.font_id.family,
                    FontFamily::Monospace,
                    "{part}"
                );
                assert_ne!(section.format.color, Color32::TRANSPARENT, "{part}");
            }
        }
    }
}
