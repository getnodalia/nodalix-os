//! A PDF in the window: every page in one scrolling column, drawn as it comes into view, with
//! the strip of pages beside it, searching, selecting, marking up and notes.

use std::collections::HashMap;

use nodalix_nui::theme::Look;
use nodalix_nui::ui::{
    self, pos2, vec2, Color32, CornerRadius, Id, Key, Modifiers, Pos2, Rect, Sense, Stroke,
    StrokeKind, Ui,
};
use nodalix_nui::{forms, widgets};
use vista_core::lazy;
use vista_core::pdfgeom::{first_from, Cursor, Rect as Area};
use vista_core::pdfpages::Op;

use crate::document::{page_shape, Document, Grain, Selection, Undone};
use crate::i18n::tr;
use crate::markup::Markup;
use crate::photo::choice;
use crate::thumbs::{Strip, STRIP};

/// The space left on each side of a page at zoom 1.
const MARGIN: f32 = 24.0;
/// The space above and below each page.
const GAP: f32 = 12.0;
/// The narrowest and widest a page is made to fit.
const FIT: std::ops::RangeInclusive<f32> = 320.0..=1600.0;
const MIN: f32 = 0.4;
const MAX: f32 = 4.0;
/// Pages searched on each frame.
const CHUNK: i32 = 6;

/// What can be done to a page, from the menu and the strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageAction {
    Left,
    Right,
    Insert,
    Delete,
    /// The page dragged here, from this place.
    Move(i32),
}

/// The page menu: label, icon and what it does.
pub const PAGE_ACTIONS: &[(&str, &str, PageAction)] = &[
    ("Rotate page left", "rotate-ccw", PageAction::Left),
    ("Rotate page right", "rotate", PageAction::Right),
    ("Insert pages from file…", "new-item", PageAction::Insert),
    ("Delete page", "delete", PageAction::Delete),
];

struct Find {
    query: String,
    /// The text being looked for, once typing stopped changing it.
    looked: String,
    hits: Vec<(i32, Area)>,
    cursor: Cursor,
    /// The next page to search.
    next: i32,
    /// The page the search began on: its results come first.
    start: i32,
    jumped: bool,
    focus: bool,
}

struct Note {
    page: i32,
    /// Where on the page, in points.
    at: (f64, f64),
    text: String,
    focus: bool,
}

/// Where the column was, to stay there when the pages change size.
#[derive(Clone, Copy)]
struct Anchor {
    page: i32,
    /// How far down that page, from 0 to 1.
    down: f32,
    width: f32,
}

pub struct Pdf {
    pub document: Document,
    zoom: f32,
    /// Pages drawn: the pixel width each was drawn at, and the picture.
    drawn: HashMap<i32, (i32, ui::TextureHandle)>,
    pub sidebar: bool,
    strip: Strip,
    find: Option<Find>,
    selection: Option<Selection>,
    /// The page and point where a selecting drag began.
    press: Option<(i32, (f64, f64))>,
    /// The buttons under a selection are showing.
    actions: bool,
    note_mode: bool,
    note: Option<Note>,
    /// Scroll so that `y` points down `page` is `lead` pixels from the top.
    go: Option<(i32, f64, f32)>,
    /// Scroll by this many window heights.
    turn: f32,
    anchor: Option<Anchor>,
    /// The page in view, from 1.
    current: i32,
}

impl Pdf {
    pub fn new(document: Document) -> Self {
        let sidebar = document.pages() > 1;
        Self {
            document,
            zoom: 1.0,
            drawn: HashMap::new(),
            sidebar,
            strip: Strip::default(),
            find: None,
            selection: None,
            press: None,
            actions: false,
            note_mode: false,
            note: None,
            go: None,
            turn: 0.0,
            anchor: None,
            current: 1,
        }
    }

    pub fn pages(&self) -> i32 {
        self.document.pages()
    }

    /// The page at the top of the window, from 1.
    pub fn current_page(&self) -> i32 {
        self.current
    }

    pub fn zoom_in(&mut self) {
        self.zoom = (self.zoom * 1.25).clamp(MIN, MAX);
    }

    pub fn zoom_out(&mut self) {
        self.zoom = (self.zoom * 0.8).clamp(MIN, MAX);
    }

    pub fn reset_zoom(&mut self) {
        self.zoom = 1.0;
    }

    pub fn scroll_pages(&mut self, pages: f32) {
        self.turn = pages;
    }

    pub fn goto(&mut self, page: i32) {
        let page = page.clamp(0, self.pages() - 1);
        self.current = page + 1;
        self.go = Some((page, 0.0, GAP));
    }

    pub fn has_selection(&self) -> bool {
        self.selection.is_some()
    }

    /// Leaves the note being written or the find bar. `false` when there was neither.
    pub fn leave(&mut self) -> bool {
        self.note.take().is_some() || self.find.take().is_some()
    }

    pub fn note_mode(&self) -> bool {
        self.note_mode
    }

    /// While on, a click on a page asks for a note to put there.
    pub fn set_note_mode(&mut self, on: bool) {
        self.note_mode = on;
        self.note = None;
        if on {
            self.clear_selection();
        }
    }

    fn clear_selection(&mut self) {
        self.selection = None;
        self.actions = false;
    }

    pub fn copy(&self, ctx: &ui::Context) {
        if let Some(selection) = &self.selection {
            ctx.copy_text(selection.text.trim_end().to_string());
        }
    }

    /// Marks up the selected text.
    pub fn mark(&mut self, kind: Markup) {
        let Some(selection) = self.selection.take() else {
            return;
        };
        self.actions = false;
        if self.document.mark(&selection, kind) {
            self.redraw(selection.page);
        }
    }

    fn redraw(&mut self, page: i32) {
        self.drawn.remove(&page);
        self.strip.forget(page);
    }

    pub fn undo(&mut self) {
        match self.document.undo() {
            Undone::Page(page) => self.redraw(page),
            Undone::Pages => self.pages_changed(),
            Undone::Nothing => {}
        }
    }

    /// The document is another one (its pages changed, or it was read again).
    pub fn pages_changed(&mut self) {
        self.drawn.clear();
        self.strip.clear();
        self.clear_selection();
        self.note = None;
        self.anchor = None;
        self.current = self.current.clamp(1, self.pages().max(1));
        if let Some(find) = &mut self.find {
            find.looked.clear();
        }
    }

    /// Changes the pages: what is said when it cannot be done.
    pub fn change_pages(&mut self, page: i32, action: PageAction) -> Result<(), String> {
        let at = page.clamp(0, self.pages() - 1) as usize;
        let (op, then) = match action {
            PageAction::Left => (
                Op::Rotate {
                    page: at,
                    quarter_turns: -1,
                },
                at,
            ),
            PageAction::Right => (
                Op::Rotate {
                    page: at,
                    quarter_turns: 1,
                },
                at,
            ),
            PageAction::Delete => (
                Op::Delete { page: at },
                at.min((self.pages() as usize).saturating_sub(2)),
            ),
            PageAction::Move(from) if from as usize != at => (
                Op::Move {
                    from: from.max(0) as usize,
                    to: at,
                },
                at,
            ),
            PageAction::Move(_) | PageAction::Insert => return Ok(()),
        };
        self.document.apply(&op)?;
        self.pages_changed();
        self.goto(then as i32);
        Ok(())
    }

    /// Puts the pages of another PDF after the page in view.
    pub fn insert(&mut self, other: Vec<u8>) -> Result<(), String> {
        let at = self.current as usize;
        self.document.apply(&Op::Insert { at, other })?;
        self.pages_changed();
        self.goto(at as i32);
        Ok(())
    }

    // ----- searching -------------------------------------------------------------------------

    /// Opens the bar, with the selected words in it when a few are selected.
    pub fn show_find(&mut self) {
        let picked = self
            .selection
            .as_ref()
            .map(|s| s.text.trim().to_string())
            .filter(|t| !t.is_empty() && t.chars().count() <= 60 && !t.contains('\n'));
        let start = self.current - 1;
        let find = self.find.get_or_insert_with(|| Find {
            query: String::new(),
            looked: String::new(),
            hits: Vec::new(),
            cursor: Cursor::new(0),
            next: 0,
            start,
            jumped: false,
            focus: true,
        });
        find.focus = true;
        if let Some(text) = picked {
            find.query = text;
        }
    }

    /// Goes to the next result, or the one before.
    pub fn step_result(&mut self, forward: bool) {
        let Some(find) = &mut self.find else { return };
        let at = if forward {
            find.cursor.forward()
        } else {
            find.cursor.back()
        };
        if let Some(at) = at {
            self.reveal(at);
        }
    }

    fn reveal(&mut self, at: usize) {
        if let Some((page, area)) = self.find.as_ref().and_then(|f| f.hits.get(at)) {
            self.go = Some((*page, area.y1, 90.0));
        }
    }

    /// Searches a few more pages of the document each frame.
    fn search(&mut self, ctx: &ui::Context) {
        let pages = self.pages();
        let here = self.current - 1;
        let Some(find) = &mut self.find else { return };
        if find.looked != find.query {
            find.looked = find.query.clone();
            find.hits.clear();
            find.cursor = Cursor::new(0);
            find.next = 0;
            find.start = here;
            find.jumped = false;
        }
        if find.looked.is_empty() || find.next >= pages {
            return;
        }
        let end = (find.next + CHUNK).min(pages);
        for page in find.next..end {
            let found = self.document.find(page, &find.looked);
            find.hits.extend(found.into_iter().map(|area| (page, area)));
        }
        find.next = end;
        find.cursor.grow(find.hits.len());
        let at: Vec<i32> = find.hits.iter().map(|h| h.0).collect();
        // The first result shown is one at or after where the person was.
        let ready = at.iter().any(|p| *p >= find.start) || end >= pages;
        let target = (!find.jumped && ready)
            .then(|| first_from(&at, find.start))
            .flatten();
        if end < pages {
            ctx.request_repaint();
        }
        if let Some(target) = target {
            find.cursor.set(target);
            find.jumped = true;
            self.reveal(target);
        }
    }

    /// "3 of 12", or what there is to say instead.
    fn count(&self) -> String {
        let Some(find) = &self.find else {
            return String::new();
        };
        let going = if find.next < self.pages() && !find.looked.is_empty() {
            "…"
        } else {
            ""
        };
        match (find.cursor.len(), find.cursor.at()) {
            (0, _) if !going.is_empty() || find.looked.is_empty() => String::new(),
            (0, _) => tr("No results").to_string(),
            (len, Some(at)) => format!("{} {} {len}{going}", at + 1, tr("of")),
            (len, None) => format!("{len}{going}"),
        }
    }

    fn find_bar(&mut self, ui: &mut Ui, look: &Look) {
        let count = self.count();
        let Some(find) = &mut self.find else { return };
        let mut step = None;
        let mut close = false;
        ui::Frame::NONE
            .inner_margin(ui::Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.allocate_ui(vec2(look.size(280.0), 36.0), |ui| {
                        let name = tr("Find in document");
                        let field = forms::field(ui, look, &mut find.query, name, 1);
                        if std::mem::take(&mut find.focus) {
                            field.request_focus();
                        }
                        if forms::enter(ui, &field) {
                            let back = ui.input(|i| i.modifiers.shift);
                            step = Some(!back);
                            field.request_focus();
                        }
                    });
                    if widgets::icon_button(ui, look, "arrow-up", tr("Previous result")).clicked() {
                        step = Some(false);
                    }
                    if widgets::icon_button(ui, look, "arrow-down", tr("Next result")).clicked() {
                        step = Some(true);
                    }
                    ui.label(ui::RichText::new(count).color(look.quiet()));
                    ui.with_layout(ui::Layout::right_to_left(ui::Align::Center), |ui| {
                        if widgets::icon_button(ui, look, "close", tr("Close search")).clicked() {
                            close = true;
                        }
                    });
                });
            });
        if let Some(forward) = step {
            self.step_result(forward);
        }
        if close {
            self.find = None;
        }
    }

    // ----- the window ------------------------------------------------------------------------

    pub fn show(&mut self, ui: &mut Ui, look: &Look) -> Option<(i32, PageAction)> {
        self.search(ui.ctx());
        self.find_bar(ui, look);
        let full = ui.available_rect_before_wrap();
        ui.painter().rect_filled(
            full,
            CornerRadius::ZERO,
            look.color(look.palette.surface_sunken),
        );
        let mut asked = None;
        let mut pages = full;
        if self.sidebar {
            let side = Rect::from_min_size(full.min, vec2(STRIP, full.height()));
            pages.min.x = side.right() + 1.0;
            let mut ui = ui.new_child(ui::UiBuilder::new().id_salt("strip").max_rect(side));
            let used = self
                .strip
                .show(&mut ui, look, &self.document, self.current - 1);
            if let Some(page) = used.go {
                self.goto(page);
            }
            asked = used.action;
            ui.painter().vline(
                side.right(),
                side.y_range(),
                Stroke::new(1.0, look.color(look.palette.border_subtle)),
            );
        }
        let mut ui = ui.new_child(ui::UiBuilder::new().id_salt("pages").max_rect(pages));
        self.column(&mut ui, look);
        asked
    }

    fn column(&mut self, ui: &mut Ui, look: &Look) {
        let area = ui.available_rect_before_wrap();
        let fit = (area.width() - 2.0 * MARGIN)
            .clamp(*FIT.start(), *FIT.end())
            .round();
        let width = (fit * self.zoom).round();
        let count = self.pages();
        let mut tops = Vec::with_capacity(count as usize + 1);
        let mut heights = Vec::with_capacity(count as usize);
        let mut y = 0.0_f32;
        for page in 0..count {
            let (pw, ph) = self.document.size(page);
            let height = page_shape(pw, ph, width as i32)
                .map_or_else(|| (width * 4.0 / 3.0).round(), |(_, h)| h as f32);
            tops.push(y + GAP);
            heights.push(height);
            y += height + 2.0 * GAP;
        }
        let scale = |page: i32| {
            let points = self.document.size(page).0 as f32;
            if points > 0.0 {
                width / points
            } else {
                1.0
            }
        };

        let mut offset = None;
        if let Some((page, down, lead)) = self.go.take() {
            let page = page.clamp(0, count - 1);
            offset = Some(tops[page as usize] + down as f32 * scale(page) - lead);
        } else if let Some(anchor) = self.anchor.filter(|a| (a.width - width).abs() > 0.5) {
            // The pages are another size: stay on the same spot of the same page.
            let page = anchor.page.clamp(0, count - 1) as usize;
            offset = Some(tops[page] + anchor.down * heights[page]);
        }
        let turn = std::mem::take(&mut self.turn);
        if turn != 0.0 {
            ui.scroll_with_delta(vec2(0.0, -turn * area.height() * 0.9));
        }

        let mut scroll = ui::ScrollArea::both()
            .id_salt("vista-pages")
            .auto_shrink(false);
        if let Some(offset) = offset {
            scroll = scroll.vertical_scroll_offset(offset.max(0.0));
        }
        let mut shown = Vec::new();
        let mut rects = HashMap::new();
        scroll.show_viewport(ui, |ui, viewport| {
            if turn != 0.0 {
                ui.scroll_with_delta(vec2(0.0, -turn * viewport.height() * 0.9));
            }
            let wide = (width + 2.0 * MARGIN).max(ui.available_width());
            let (content, _) = ui.allocate_exact_size(vec2(wide, y), Sense::hover());
            let left = content.left() + ((wide - width) / 2.0).max(0.0);
            for page in 0..count {
                let (top, height) = (tops[page as usize], heights[page as usize]);
                if top + height < viewport.min.y || top > viewport.max.y {
                    continue;
                }
                let rect =
                    Rect::from_min_size(pos2(left, content.top() + top), vec2(width, height));
                shown.push(page);
                rects.insert(page, rect);
                self.page(ui, look, page, rect, width);
            }
            // The page under a line a third of the way down the window.
            let line = viewport.min.y + viewport.height() / 3.0;
            let under = tops.iter().rposition(|top| *top - GAP <= line).unwrap_or(0) as i32;
            let first = tops
                .iter()
                .zip(&heights)
                .position(|(top, height)| top + height > viewport.min.y)
                .unwrap_or(0);
            self.current = under + 1;
            self.anchor = Some(Anchor {
                page: first as i32,
                down: (viewport.min.y - tops[first]) / heights[first].max(1.0),
                width,
            });
        });
        self.draw_next(ui.ctx(), &shown, width);
        self.popups(ui, look, &rects, width);
    }

    /// Draws the page most worth drawing and gives back the pictures of the pages far away.
    fn draw_next(&mut self, ctx: &ui::Context, shown: &[i32], width: f32) {
        self.drawn.retain(|page, _| lazy::keep(*page, shown));
        let pixels = (width * ctx.pixels_per_point()).round() as i32;
        let stale: Vec<i32> = (0..self.pages())
            .filter(|p| self.drawn.get(p).is_none_or(|(w, _)| *w != pixels))
            .collect();
        let Some(page) = lazy::next(shown, &stale) else {
            return;
        };
        let Some(bitmap) = self.document.render(page, pixels) else {
            return;
        };
        let image =
            ui::ColorImage::from_rgba_premultiplied([bitmap.width, bitmap.height], &bitmap.rgba);
        let texture = ctx.load_texture("vista-page", image, ui::TextureOptions::LINEAR);
        self.drawn.insert(page, (pixels, texture));
        ctx.request_repaint();
    }

    /// One page: its picture, what was found and selected on it, and the pointer.
    fn page(&mut self, ui: &mut Ui, look: &Look, page: i32, rect: Rect, width: f32) {
        let painter = ui.painter();
        painter.add(
            ui::Shadow {
                offset: [0, 1],
                blur: 6,
                spread: 0,
                color: Color32::from_black_alpha(50),
            }
            .as_shape(rect, CornerRadius::same(2)),
        );
        painter.rect_filled(rect, CornerRadius::same(2), Color32::WHITE);
        if let Some((_, texture)) = self.drawn.get(&page) {
            painter.image(
                texture.id(),
                rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        let points = self.document.size(page).0 as f32;
        let scale = if points > 0.0 { width / points } else { 1.0 };
        let on_screen = |a: &Area| {
            Rect::from_min_max(
                rect.min + vec2(a.x1 as f32, a.y1 as f32) * scale,
                rect.min + vec2(a.x2 as f32, a.y2 as f32) * scale,
            )
        };
        if let Some(find) = &self.find {
            let current = find.cursor.at();
            for (at, (_, area)) in find
                .hits
                .iter()
                .enumerate()
                .filter(|(_, (p, _))| *p == page)
            {
                let colour = if Some(at) == current {
                    Color32::from_rgba_unmultiplied(255, 140, 0, 140)
                } else {
                    Color32::from_rgba_unmultiplied(255, 217, 0, 102)
                };
                painter.rect_filled(on_screen(area), CornerRadius::ZERO, colour);
            }
        }
        if let Some(selection) = self.selection.as_ref().filter(|s| s.page == page) {
            for line in &selection.lines {
                painter.rect_filled(
                    on_screen(line),
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(38, 115, 242, 76),
                );
            }
        }
        if self.note.as_ref().is_some_and(|n| n.page == page) {
            let at = self.note.as_ref().map_or((0.0, 0.0), |n| n.at);
            painter.rect_stroke(
                Rect::from_min_size(
                    rect.min + vec2(at.0 as f32, at.1 as f32) * scale,
                    vec2(20.0, 20.0) * scale,
                ),
                CornerRadius::same(3),
                Stroke::new(2.0, look.color(look.palette.accent_default)),
                StrokeKind::Inside,
            );
        }
        self.pointer(ui, page, rect, scale);
    }

    fn pointer(&mut self, ui: &mut Ui, page: i32, rect: Rect, scale: f32) {
        let response = ui.interact(
            rect,
            Id::unique(("vista-page", page)),
            Sense::click_and_drag(),
        );
        let name = format!("{} {}", tr("Page"), page + 1);
        response.widget_info(|| ui::WidgetInfo::labeled(ui::Role::Image, true, &name));
        if response.hovered() {
            ui.ctx().set_cursor_icon(if self.note_mode {
                ui::CursorIcon::Crosshair
            } else {
                ui::CursorIcon::Text
            });
        }
        let to_page = |at: Pos2| {
            let p = (at - rect.min) / scale;
            (f64::from(p.x), f64::from(p.y))
        };
        if !self.note_mode {
            if response.drag_started() {
                self.press = ui
                    .input(|i| i.pointer.press_origin())
                    .map(|p| (page, to_page(p)));
                self.actions = false;
            }
            if let (Some((from_page, from)), Some(at)) =
                (self.press, response.interact_pointer_pos())
            {
                if from_page == page && (response.dragged() || response.drag_stopped()) {
                    self.selection = self
                        .document
                        .select(page, from, to_page(at), Grain::Letters);
                }
            }
            if response.drag_stopped() {
                self.press = None;
                self.actions = self.selection.is_some();
            }
        }
        if let Some(at) = response
            .interact_pointer_pos()
            .filter(|_| response.clicked())
        {
            let here = to_page(at);
            if self.note_mode {
                self.note = Some(Note {
                    page,
                    at: here,
                    text: String::new(),
                    focus: true,
                });
            } else if response.triple_clicked() || response.double_clicked() {
                let grain = if response.triple_clicked() {
                    Grain::Line
                } else {
                    Grain::Word
                };
                let after = (here.0 + 1.0, here.1 + 1.0);
                self.selection = self.document.select(page, here, after, grain);
                self.actions = self.selection.is_some();
            } else {
                self.clear_selection();
            }
        }
        if let Some(at) = response.hover_pos() {
            if let Some(words) = self.document.note_at(page, to_page(at)) {
                response.on_hover_text_at_pointer(words);
            }
        }
    }

    /// The buttons under a selection and the little window for a note.
    fn popups(&mut self, ui: &Ui, look: &Look, rects: &HashMap<i32, Rect>, width: f32) {
        let place = |document: &Document, page: i32, x: f64, y: f64| {
            let rect = rects.get(&page)?;
            let points = document.size(page).0 as f32;
            let scale = if points > 0.0 { width / points } else { 1.0 };
            Some(rect.min + vec2(x as f32, y as f32) * scale)
        };
        let under = self
            .selection
            .as_ref()
            .filter(|_| self.actions)
            .and_then(|s| {
                let line = s.lines.last()?;
                place(&self.document, s.page, line.x1, line.y2)
            });
        if let Some(at) = under {
            let mut picked = None;
            popup(ui, "vista-selection", at + vec2(0.0, 4.0), |ui| {
                ui.horizontal(|ui| {
                    for (label, kind) in [
                        ("Copy", None),
                        ("Highlight", Some(Markup::Highlight)),
                        ("Underline", Some(Markup::Underline)),
                        ("Strikethrough", Some(Markup::Strikeout)),
                    ] {
                        if choice(ui, look, tr(label), false).clicked() {
                            picked = Some(kind);
                        }
                    }
                });
            });
            match picked {
                Some(Some(kind)) => self.mark(kind),
                Some(None) => {
                    self.copy(ui.ctx());
                    self.actions = false;
                }
                None => {}
            }
        }
        let at = self
            .note
            .as_ref()
            .and_then(|n| place(&self.document, n.page, n.at.0, n.at.1));
        let (Some(at), Some(note)) = (at, &mut self.note) else {
            return;
        };
        let mut add = false;
        let mut leave = false;
        popup(ui, "vista-note", at + vec2(0.0, 24.0), |ui| {
            ui.set_width(look.size(260.0));
            let field = forms::field(ui, look, &mut note.text, tr("Note"), 4);
            if std::mem::take(&mut note.focus) {
                field.request_focus();
            }
            ui.add_space(4.0);
            ui.with_layout(ui::Layout::right_to_left(ui::Align::Center), |ui| {
                add = choice(ui, look, tr("Add note"), true).clicked();
            });
            leave = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        });
        if add {
            let (page, at, words) = (note.page, note.at, note.text.trim().to_string());
            self.note = None;
            if !words.is_empty() && self.document.note(page, at, &words) {
                self.redraw(page);
                self.note_mode = false;
            }
        } else if leave {
            self.note = None;
        }
    }
}

fn popup(ui: &Ui, id: &str, at: Pos2, add: impl FnOnce(&mut Ui)) {
    ui::Area::new(Id::unique(id))
        .fixed_pos(at)
        .order(ui::Order::Foreground)
        .constrain_to(ui.ctx().content_rect())
        .show(ui.ctx(), |ui| {
            ui::Frame::popup(ui.style()).show(ui, add);
        });
}
