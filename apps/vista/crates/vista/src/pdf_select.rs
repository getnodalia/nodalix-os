//! Working on the text of a PDF with the pointer: selecting it, copying it, marking it up, and
//! putting notes on a page.

use std::rc::{Rc, Weak};

use ndl::gtk::{self, gdk, glib, prelude::*};
use nodalia_gtk as ndl;
use vista_core::pdfgeom::{join_lines, Rect};

use crate::i18n::tr;
use crate::markup::{self, Markup};
use crate::pdf::{PdfView, Slot};

/// The selection is asked of poppler at this many pixels to the point, so that the lines it
/// gives back are not rounded to whole points.
const REGION_SCALE: f64 = 4.0;
/// A drag shorter than this many pixels is a click.
const CLICK: f64 = 4.0;

/// The text selected on one page.
pub struct Selection {
    pub page: i32,
    /// One rectangle per line, in points from the page's top left corner.
    pub lines: Vec<Rect>,
    pub text: String,
}

impl PdfView {
    pub(crate) fn attach_gestures(self: &Rc<Self>, slot: &Rc<Slot>) {
        let marks = &slot.marks;
        marks.set_cursor_from_name(Some(if self.note_mode.get() {
            "crosshair"
        } else {
            "text"
        }));
        marks.set_has_tooltip(true);

        let drag = gtk::GestureDrag::new();
        drag.set_button(gdk::BUTTON_PRIMARY);
        let (weak, held) = (Rc::downgrade(self), Rc::downgrade(slot));
        drag.connect_drag_begin({
            let weak = weak.clone();
            move |_, _, _| {
                if let Some(this) = weak.upgrade() {
                    this.dismiss_popover();
                }
            }
        });
        drag.connect_drag_update({
            let (weak, held) = (weak.clone(), held.clone());
            move |gesture, dx, dy| {
                let (Some(this), Some(slot), Some((x, y))) =
                    (weak.upgrade(), held.upgrade(), gesture.start_point())
                else {
                    return;
                };
                if !this.note_mode.get() && dx.hypot(dy) >= CLICK {
                    this.select_area(
                        &slot,
                        (x, y),
                        (x + dx, y + dy),
                        poppler::SelectionStyle::Glyph,
                    );
                }
            }
        });
        drag.connect_drag_end({
            let (weak, held) = (weak.clone(), held.clone());
            move |_, dx, dy| {
                let (Some(this), Some(slot)) = (weak.upgrade(), held.upgrade()) else {
                    return;
                };
                if this.note_mode.get() {
                    return;
                }
                if dx.hypot(dy) < CLICK {
                    this.clear_selection();
                } else if this.has_selection() {
                    this.show_actions(&slot);
                }
            }
        });
        marks.add_controller(drag);

        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        click.connect_released({
            let (weak, held) = (weak.clone(), held.clone());
            move |_, presses, x, y| {
                let (Some(this), Some(slot)) = (weak.upgrade(), held.upgrade()) else {
                    return;
                };
                if this.note_mode.get() {
                    this.ask_note(&slot, x, y);
                    return;
                }
                let style = match presses {
                    2 => poppler::SelectionStyle::Word,
                    3 => poppler::SelectionStyle::Line,
                    _ => return,
                };
                this.select_area(&slot, (x, y), (x + 1.0, y + 1.0), style);
                if this.has_selection() {
                    this.show_actions(&slot);
                }
            }
        });
        marks.add_controller(click);

        marks.connect_query_tooltip(move |_, x, y, _, tip| {
            let (Some(this), Some(slot)) = (weak.upgrade(), held.upgrade()) else {
                return false;
            };
            match this.note_at(&slot, f64::from(x), f64::from(y)) {
                Some(text) => {
                    tip.set_text(Some(&text));
                    true
                }
                None => false,
            }
        });
    }

    /// The words of a note or comment under a point of a page, if there are any.
    fn note_at(&self, slot: &Slot, x: f64, y: f64) -> Option<String> {
        let page = self.document.borrow().page(slot.index.get())?;
        let (_, height) = page.size();
        let scale = slot.scale();
        let (px, py) = (x / scale, height - y / scale);
        markup::existing(&page)
            .into_iter()
            .find(|e| e.area.contains(px, py))
            .map(|e| e.contents)
    }

    // ----- selecting -------------------------------------------------------------------------

    pub fn has_selection(&self) -> bool {
        self.selection.borrow().is_some()
    }

    fn select_area(
        &self,
        slot: &Slot,
        a: (f64, f64),
        b: (f64, f64),
        style: poppler::SelectionStyle,
    ) {
        let index = slot.index.get();
        let scale = slot.scale();
        let area = Rect::from_corners((a.0 / scale, a.1 / scale), (b.0 / scale, b.1 / scale));
        let Some(page) = self.document.borrow().page(index) else {
            return;
        };
        let mut rect = poppler::Rectangle::new();
        rect.set_x1(area.x1);
        rect.set_y1(area.y1);
        rect.set_x2(area.x2);
        rect.set_y2(area.y2);
        let text = page
            .selected_text(style, &mut rect)
            .map(|t| t.to_string())
            .unwrap_or_default();
        let lines = page
            .selected_region(REGION_SCALE, style, &mut rect)
            .map(|region| {
                let rects: Vec<Rect> = (0..region.num_rectangles())
                    .map(|i| {
                        let r = region.rectangle(i);
                        Rect {
                            x1: f64::from(r.x()) / REGION_SCALE,
                            y1: f64::from(r.y()) / REGION_SCALE,
                            x2: f64::from(r.x() + r.width()) / REGION_SCALE,
                            y2: f64::from(r.y() + r.height()) / REGION_SCALE,
                        }
                    })
                    .collect();
                join_lines(&rects)
            })
            .unwrap_or_default();
        let had = self.has_selection();
        *self.selection.borrow_mut() =
            (!text.trim().is_empty() && !lines.is_empty()).then_some(Selection {
                page: index,
                lines,
                text,
            });
        self.redraw_marks();
        if had != self.has_selection() {
            self.notify();
        }
    }

    pub(crate) fn clear_selection(&self) {
        self.dismiss_popover();
        if self.selection.borrow_mut().take().is_some() {
            self.redraw_marks();
            self.notify();
        }
    }

    /// Puts the selected words on the clipboard.
    pub fn copy_selection(&self) {
        let text = self.selection.borrow().as_ref().map(|s| s.text.clone());
        if let Some(text) = text {
            self.widget.clipboard().set_text(text.trim_end());
        }
    }

    // ----- what to do with a selection --------------------------------------------------------

    fn show_actions(self: &Rc<Self>, slot: &Rc<Slot>) {
        self.dismiss_popover();
        let Some(line) = self
            .selection
            .borrow()
            .as_ref()
            .and_then(|s| s.lines.last().copied())
        else {
            return;
        };
        let scale = slot.scale();
        let area = line.scaled(scale);
        let popover = anchored(&slot.marks, &area);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        let actions: [(&str, Option<Markup>); 4] = [
            (tr("Copy"), None),
            (tr("Highlight"), Some(Markup::Highlight)),
            (tr("Underline"), Some(Markup::Underline)),
            (tr("Strikethrough"), Some(Markup::Strikeout)),
        ];
        for (label, kind) in actions {
            let button = gtk::Button::with_label(label);
            button.add_css_class("flat");
            let weak = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                let Some(this) = weak.upgrade() else { return };
                match kind {
                    Some(kind) => this.mark(kind),
                    None => this.copy_selection(),
                }
                this.dismiss_later();
            });
            row.append(&button);
        }
        popover.set_child(Some(&row));
        popover.popup();
        *self.popover.borrow_mut() = Some(popover);
    }

    /// Marks up the selected text.
    pub(crate) fn mark(self: &Rc<Self>, kind: Markup) {
        let Some(selection) = self.selection.borrow_mut().take() else {
            return;
        };
        let document = self.document.borrow().clone();
        let Some(page) = document.page(selection.page) else {
            return;
        };
        let height = page.size().1;
        // The page's own coordinates run up from the bottom edge.
        let lines: Vec<Rect> = selection.lines.iter().map(|l| l.flipped(height)).collect();
        if let Some(annot) = markup::add_markup(&document, &page, kind, &lines) {
            self.log.borrow_mut().push((selection.page, annot));
            self.refresh_page(selection.page);
        }
        self.redraw_marks();
        self.notify();
    }

    // ----- notes ------------------------------------------------------------------------------

    pub fn note_mode(&self) -> bool {
        self.note_mode.get()
    }

    /// While on, a click on a page asks for a note to put there.
    pub fn set_note_mode(&self, on: bool) {
        if self.note_mode.replace(on) == on {
            return;
        }
        self.clear_selection();
        let cursor = if on { "crosshair" } else { "text" };
        for slot in self.slots.borrow().values() {
            slot.marks.set_cursor_from_name(Some(cursor));
        }
    }

    fn ask_note(self: &Rc<Self>, slot: &Rc<Slot>, x: f64, y: f64) {
        self.dismiss_popover();
        let spot = Rect::from_corners((x, y), (x + 1.0, y + 1.0));
        let popover = anchored(&slot.marks, &spot);
        let text = gtk::TextView::new();
        let text_view = text.clone();
        text.set_wrap_mode(gtk::WrapMode::WordChar);
        text.set_left_margin(6);
        text.set_right_margin(6);
        text.set_top_margin(4);
        text.set_bottom_margin(4);
        let scrolled = gtk::ScrolledWindow::new();
        scrolled.set_child(Some(&text));
        scrolled.set_min_content_width(240);
        scrolled.set_min_content_height(90);
        let add = gtk::Button::with_label(tr("Add note"));
        add.add_css_class("suggested-action");
        add.set_halign(gtk::Align::End);
        let column = gtk::Box::new(gtk::Orientation::Vertical, 6);
        column.append(&scrolled);
        column.append(&add);
        popover.set_child(Some(&column));

        let (weak, held) = (Rc::downgrade(self), Rc::downgrade(slot));
        add.connect_clicked(move |_| {
            let (Some(this), Some(slot)) = (weak.upgrade(), held.upgrade()) else {
                return;
            };
            let buffer = text.buffer();
            let words = buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), false)
                .to_string();
            if !words.trim().is_empty() {
                this.put_note(&slot, (x, y), words.trim());
            }
            this.dismiss_later();
        });
        // This one takes the keyboard, so a click elsewhere puts it away, like a menu.
        popover.set_autohide(true);
        popover.popup();
        text_view.grab_focus();
        self.editing.set(true);
        *self.popover.borrow_mut() = Some(popover);
    }

    fn put_note(self: &Rc<Self>, slot: &Slot, at: (f64, f64), words: &str) {
        let index = slot.index.get();
        let document = self.document.borrow().clone();
        let Some(page) = document.page(index) else {
            return;
        };
        let scale = slot.scale();
        let height = page.size().1;
        let place = (at.0 / scale, height - at.1 / scale);
        if let Some(annot) = markup::add_note(&document, &page, place, words) {
            self.log.borrow_mut().push((index, annot));
            self.refresh_page(index);
            self.set_note_mode(false);
            self.notify();
        }
    }

    // ----- the little windows -----------------------------------------------------------------

    /// True while a note is being written: the keys are for the note, not for the viewer.
    pub fn is_editing(&self) -> bool {
        self.editing.get()
    }

    pub(crate) fn dismiss_popover(&self) {
        self.editing.set(false);
        if let Some(popover) = self.popover.borrow_mut().take() {
            popover.popdown();
            popover.unparent();
        }
    }

    /// Closes the little window once the button that was pressed in it has finished.
    fn dismiss_later(self: &Rc<Self>) {
        let weak: Weak<Self> = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(this) = weak.upgrade() {
                this.dismiss_popover();
            }
        });
    }
}

/// A popover on `parent` that points at `area` (in the parent's pixels) and stays until it is
/// dismissed, so that the click that starts the next selection is not swallowed.
fn anchored(parent: &gtk::DrawingArea, area: &Rect) -> gtk::Popover {
    let popover = gtk::Popover::new();
    popover.set_parent(parent);
    popover.set_autohide(false);
    popover.set_position(gtk::PositionType::Bottom);
    popover.set_pointing_to(Some(&gdk::Rectangle::new(
        area.x1.floor() as i32,
        area.y1.floor() as i32,
        area.width().ceil().max(1.0) as i32,
        area.height().ceil().max(1.0) as i32,
    )));
    popover
}
