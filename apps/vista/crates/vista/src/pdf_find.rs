//! Searching a PDF: the bar above the pages, the walk through the whole document a few pages at
//! a time so that the window stays alive, and the jump to each result.

use std::cell::Cell;
use std::rc::Rc;

use ndl::gtk::{self, glib, prelude::*};
use nodalia_gtk as ndl;
use vista_core::pdfgeom::{first_from, Cursor, Rect};

use crate::i18n::tr;
use crate::pdf::PdfView;

/// Pages searched on each turn of the main loop.
const CHUNK: i32 = 6;

/// One place the text was found: the page (from 0) and the box, in points from the page's top
/// left corner.
pub struct Hit {
    pub page: i32,
    pub rect: Rect,
}

#[derive(Default)]
pub struct Find {
    pub hits: Vec<Hit>,
    pub cursor: Cursor,
    /// Counts searches; a search that finds it is not the latest stops.
    generation: u64,
    /// Every page has been searched.
    done: bool,
    searching: bool,
}

impl Find {
    /// The result showing, from 0.
    pub fn current(&self) -> Option<usize> {
        self.cursor.at()
    }
}

pub struct FindUi {
    pub bar: gtk::SearchBar,
    pub entry: gtk::SearchEntry,
    count: gtk::Label,
    previous: gtk::Button,
    next: gtk::Button,
}

impl FindUi {
    pub fn new() -> Self {
        let entry = gtk::SearchEntry::new();
        entry.set_placeholder_text(Some(tr("Find in document")));
        entry.set_width_chars(28);
        let count = gtk::Label::new(None);
        count.add_css_class("dim-label");
        count.set_width_chars(10);
        let previous = gtk::Button::from_icon_name("go-up-symbolic");
        previous.set_tooltip_text(Some(tr("Previous result")));
        let next = gtk::Button::from_icon_name("go-down-symbolic");
        next.set_tooltip_text(Some(tr("Next result")));
        let arrows = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        arrows.add_css_class("linked");
        arrows.append(&previous);
        arrows.append(&next);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.append(&entry);
        row.append(&arrows);
        row.append(&count);
        let bar = gtk::SearchBar::new();
        bar.set_child(Some(&row));
        bar.set_show_close_button(true);
        bar.connect_entry(&entry);
        Self {
            bar,
            entry,
            count,
            previous,
            next,
        }
    }
}

impl PdfView {
    pub(crate) fn connect_find(self: &Rc<Self>) {
        let ui = &self.find_ui;
        let weak = Rc::downgrade(self);
        ui.entry.connect_search_changed({
            let weak = weak.clone();
            move |entry| {
                if let Some(this) = weak.upgrade() {
                    this.search(&entry.text());
                }
            }
        });
        for (button, forward) in [(&ui.next, true), (&ui.previous, false)] {
            let weak = weak.clone();
            button.connect_clicked(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.step_result(forward);
                }
            });
        }
        ui.entry.connect_activate({
            let weak = weak.clone();
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.step_result(true);
                }
            }
        });
        ui.entry.connect_next_match({
            let weak = weak.clone();
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.step_result(true);
                }
            }
        });
        ui.entry.connect_previous_match({
            let weak = weak.clone();
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.step_result(false);
                }
            }
        });
        ui.bar.connect_search_mode_enabled_notify(move |bar| {
            if let Some(this) = weak.upgrade() {
                if bar.is_search_mode() {
                    this.search(&this.find_ui.entry.text());
                } else {
                    // Closing the bar clears what it found from the pages.
                    this.search("");
                    this.list.grab_focus();
                }
            }
        });
        self.show_count();
    }

    /// Opens the bar, with the selected words in it when a few are selected.
    pub fn show_find(&self) {
        let ui = &self.find_ui;
        let picked = self
            .selection
            .borrow()
            .as_ref()
            .map(|s| s.text.trim().to_string())
            .filter(|t| !t.is_empty() && t.chars().count() <= 60 && !t.contains('\n'));
        if let Some(text) = picked {
            ui.entry.set_text(&text);
        }
        ui.bar.set_search_mode(true);
        ui.entry.grab_focus();
        ui.entry.select_region(0, -1);
    }

    /// Starts looking for `query` through the whole document.
    pub(crate) fn search(self: &Rc<Self>, query: &str) {
        let generation = {
            let mut find = self.find.borrow_mut();
            find.generation += 1;
            find.hits.clear();
            find.cursor = Cursor::new(0);
            find.done = query.is_empty();
            find.searching = !query.is_empty();
            find.generation
        };
        self.redraw_marks();
        self.show_count();
        if query.is_empty() {
            return;
        }
        // Results from the page in view on, first; the ones above come after the walk wraps.
        let start = self.current_page() - 1;
        let progress = Rc::new(Cell::new((0_i32, false)));
        let (weak, query) = (Rc::downgrade(self), query.to_string());
        glib::idle_add_local(move || {
            let Some(this) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if this.find.borrow().generation != generation {
                return glib::ControlFlow::Break;
            }
            let (next, jumped) = progress.get();
            let (end, jumped) = this.search_pages(&query, next, start, jumped);
            progress.set((end, jumped));
            if end >= this.pages() {
                let mut find = this.find.borrow_mut();
                find.done = true;
                find.searching = false;
                drop(find);
                this.show_count();
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
    }

    /// Searches `CHUNK` pages from `from`, and shows the first result at or after page `start`
    /// once there is one. Returns where the next turn starts and whether a result was shown.
    fn search_pages(
        self: &Rc<Self>,
        query: &str,
        from: i32,
        start: i32,
        jumped: bool,
    ) -> (i32, bool) {
        let document = self.document.borrow().clone();
        let end = (from + CHUNK).min(document.n_pages());
        let mut found = Vec::new();
        for index in from..end {
            let Some(page) = document.page(index) else {
                continue;
            };
            let height = page.size().1;
            for r in page.find_text(query) {
                let rect = Rect::from_corners((r.x1(), r.y1()), (r.x2(), r.y2())).flipped(height);
                found.push(Hit { page: index, rect });
            }
        }
        let target = {
            let mut find = self.find.borrow_mut();
            find.hits.extend(found);
            let len = find.hits.len();
            find.cursor.grow(len);
            let pages: Vec<i32> = find.hits.iter().map(|h| h.page).collect();
            let ready = pages.iter().any(|p| *p >= start) || end >= document.n_pages();
            if jumped || !ready {
                None
            } else {
                first_from(&pages, start)
            }
        };
        self.redraw_marks();
        self.show_count();
        match target {
            Some(at) => {
                self.find.borrow_mut().cursor.set(at);
                self.reveal_result(at);
                (end, true)
            }
            None => (end, jumped),
        }
    }

    /// Goes to the next result, or the one before.
    pub fn step_result(self: &Rc<Self>, forward: bool) {
        let at = {
            let mut find = self.find.borrow_mut();
            if forward {
                find.cursor.forward()
            } else {
                find.cursor.back()
            }
        };
        if let Some(at) = at {
            self.reveal_result(at);
        }
    }

    fn reveal_result(self: &Rc<Self>, at: usize) {
        let place = self.find.borrow().hits.get(at).map(|h| (h.page, h.rect.y1));
        if let Some((page, y)) = place {
            self.goto(page, y, 90.0);
        }
        self.redraw_marks();
        self.show_count();
    }

    fn show_count(&self) {
        let ui = &self.find_ui;
        let find = self.find.borrow();
        let text = match (find.cursor.len(), find.cursor.at()) {
            (0, _) if find.searching || ui.entry.text().is_empty() => String::new(),
            (0, _) => tr("No results").to_string(),
            (len, Some(at)) => format!(
                "{} {} {}{}",
                at + 1,
                tr("of"),
                len,
                if find.done { "" } else { "…" }
            ),
            (len, None) => format!("{len}{}", if find.done { "" } else { "…" }),
        };
        ui.count.set_text(&text);
        let any = !find.cursor.is_empty();
        ui.previous.set_sensitive(any);
        ui.next.set_sensitive(any);
    }
}
