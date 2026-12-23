//! PDF documents: every page in one scrolling column, drawn as it comes into view, with the page
//! strip beside it. Searching, selecting and marking up live in `pdf_find.rs` and
//! `pdf_select.rs`; the strip in `thumbs.rs`.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use ndl::gtk::{self, cairo, gdk, gio, glib, prelude::*};
use nodalia_gtk as ndl;
use vista_core::lazy;
use vista_core::pdfgeom::Rect;

use crate::markup;
use crate::pdf_find::{Find, FindUi};
use crate::pdf_pages::document_from;
use crate::pdf_select::Selection;
use crate::sharp;
use crate::thumbs::Thumbs;
use crate::turns::Turns;

/// Logical width of a page at zoom 1 until the window's size is known; after that, the width of
/// the window less the margins, so that a page fits.
const BASE_WIDTH: f64 = 820.0;
/// Space left on each side of a page at zoom 1.
const MARGIN: f64 = 24.0;
/// The narrowest and widest a page is made to fit.
const FIT: std::ops::RangeInclusive<f64> = 320.0..=1600.0;
const MIN: f64 = 0.4;
const MAX: f64 = 4.0;
/// A page taller than this many widths is not a page worth drawing (a corrupt or hostile file).
const MAX_ASPECT: f64 = 20.0;
/// Pixels drawn for one page, at most: 64 MiB of memory.
const MAX_PIXELS: i64 = 16 * 1024 * 1024;

pub enum Opened {
    View(Rc<PdfView>),
    /// The document needs a password.
    Locked,
    Failed,
}

/// One row of the page column: the page, and the layer over it that shows what was found and
/// what is selected.
pub struct Slot {
    pub overlay: gtk::Overlay,
    pub picture: gtk::Picture,
    pub marks: gtk::DrawingArea,
    /// The page it shows now, from 0; -1 when it is in the pool and shows none.
    pub index: Rc<Cell<i32>>,
    /// The page's size in points.
    pub points: Cell<(f64, f64)>,
    /// Whether the page has had its turn to be drawn.
    drawn: Cell<bool>,
}

impl Slot {
    /// Pixels per point of the page as it is drawn now.
    pub fn scale(&self) -> f64 {
        let width = f64::from(self.picture.width_request());
        let points = self.points.get().0;
        if points > 0.0 && width > 0.0 {
            width / points
        } else {
            1.0
        }
    }
}

pub struct PdfView {
    /// The find bar, the page strip and the pages.
    pub widget: gtk::Box,
    pub(crate) scroller: gtk::ScrolledWindow,
    pub(crate) document: RefCell<poppler::Document>,
    pub(crate) list: gtk::ListView,
    zoom: Cell<f64>,
    /// The page width at zoom 1.
    base: Cell<f64>,
    /// Pages already drawn, by page and pixel width. Small: a page is megabytes.
    cache: RefCell<HashMap<(i32, i32), gdk::Texture>>,
    /// Draws the pages in view, one for each turn of the main loop.
    drawing: Turns,
    pub(crate) slots: RefCell<HashMap<gtk::Overlay, Rc<Slot>>>,
    pub(crate) find: RefCell<Find>,
    pub(crate) find_ui: FindUi,
    pub(crate) selection: RefCell<Option<Selection>>,
    pub(crate) popover: RefCell<Option<gtk::Popover>>,
    /// What was added since the last save, newest last: the page and the annotation.
    pub(crate) log: RefCell<Vec<(i32, poppler::Annot)>>,
    /// The file as it was before each change of pages (turned, deleted, moved, inserted), newest
    /// last, for undo. Marks put on afterwards are in `log`.
    pub(crate) snapshots: RefCell<Vec<Vec<u8>>>,
    pub(crate) note_mode: Cell<bool>,
    /// A note is being written, so the keys are for it.
    pub(crate) editing: Cell<bool>,
    sidebar: gtk::Revealer,
    thumbs: OnceCell<Rc<Thumbs>>,
    last_page: Cell<i32>,
    changed: RefCell<Option<Rc<dyn Fn()>>>,
    failed: RefCell<Option<Failed>>,
}

/// What is told when a change to the pages could not be made.
type Failed = Rc<dyn Fn(String)>;

pub fn open(uri: &str) -> Opened {
    match poppler::Document::from_file(uri, None) {
        Ok(document) if document.n_pages() > 0 => Opened::View(PdfView::new(document)),
        Ok(_) => Opened::Failed,
        Err(error) if error.matches(poppler::Error::Encrypted) => Opened::Locked,
        Err(_) => Opened::Failed,
    }
}

impl PdfView {
    fn new(document: poppler::Document) -> Rc<Self> {
        let list = gtk::ListView::new(None::<gtk::NoSelection>, None::<gtk::ListItemFactory>);
        list.add_css_class("vista-pages");
        list.set_can_target(true);
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_child(Some(&list));
        scroller.set_hexpand(true);
        scroller.set_vexpand(true);
        scroller.set_hscrollbar_policy(gtk::PolicyType::Automatic);
        let multi = document.n_pages() > 1;
        let sidebar = gtk::Revealer::new();
        sidebar.set_transition_type(gtk::RevealerTransitionType::SlideRight);
        sidebar.set_reveal_child(multi);
        let this = Rc::new(Self {
            widget: gtk::Box::new(gtk::Orientation::Vertical, 0),
            scroller,
            document: RefCell::new(document),
            list,
            zoom: Cell::new(1.0),
            base: Cell::new(BASE_WIDTH),
            cache: RefCell::new(HashMap::new()),
            drawing: Turns::default(),
            slots: RefCell::new(HashMap::new()),
            find: RefCell::new(Find::default()),
            find_ui: FindUi::new(),
            selection: RefCell::new(None),
            popover: RefCell::new(None),
            log: RefCell::new(Vec::new()),
            snapshots: RefCell::new(Vec::new()),
            note_mode: Cell::new(false),
            editing: Cell::new(false),
            sidebar,
            thumbs: OnceCell::new(),
            last_page: Cell::new(1),
            changed: RefCell::new(None),
            failed: RefCell::new(None),
        });
        this.build();
        this
    }

    fn build(self: &Rc<Self>) {
        let thumbs = Thumbs::new(self);
        self.sidebar.set_child(Some(&thumbs.widget));
        let _ = self.thumbs.set(thumbs);

        let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        body.append(&self.sidebar);
        body.append(&gtk::Separator::new(gtk::Orientation::Vertical));
        body.append(&self.scroller);
        self.widget.append(&self.find_ui.bar);
        self.widget.append(&body);
        self.widget.set_hexpand(true);
        self.widget.set_vexpand(true);
        self.factory();
        self.fill();
        self.connect_find();

        // The pages are made to fit the window, now and whenever it changes size.
        let weak = Rc::downgrade(self);
        self.scroller
            .hadjustment()
            .connect_page_size_notify(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.refit();
                }
            });
        let weak = Rc::downgrade(self);
        self.scroller.vadjustment().connect_value_changed(move |_| {
            if let Some(this) = weak.upgrade() {
                this.page_moved();
                this.draw_soon();
            }
        });
        // The pages were laid out again, or the window changed height.
        let weak = Rc::downgrade(self);
        self.scroller.vadjustment().connect_changed(move |_| {
            if let Some(this) = weak.upgrade() {
                this.draw_soon();
            }
        });
    }

    /// Calls `run` whenever the page showing or the saved state changes.
    pub fn connect_changed(&self, run: impl Fn() + 'static) {
        *self.changed.borrow_mut() = Some(Rc::new(run));
    }

    /// Calls `run` with the reason when a change to the pages could not be made.
    pub fn connect_failed(&self, run: impl Fn(String) + 'static) {
        *self.failed.borrow_mut() = Some(Rc::new(run));
    }

    pub(crate) fn fail(&self, reason: String) {
        let run = self.failed.borrow().clone();
        if let Some(run) = run {
            run(reason);
        }
    }

    pub(crate) fn notify(&self) {
        let run = self.changed.borrow().clone();
        if let Some(run) = run {
            run();
        }
    }

    fn page_moved(&self) {
        let page = self.current_page();
        if page != self.last_page.get() {
            self.last_page.set(page);
            if let Some(thumbs) = self.thumbs.get() {
                thumbs.select(page);
            }
            self.notify();
        }
    }

    pub fn pages(&self) -> i32 {
        self.document.borrow().n_pages()
    }

    /// The page at the top of the window, from 1.
    pub fn current_page(&self) -> i32 {
        let adjustment = self.scroller.vadjustment();
        // The page under a line a third of the way down the window, where pages are drawn.
        let line = adjustment.page_size() / 3.0;
        let under = self.slots.borrow().values().find_map(|slot| {
            // Rows out of sight are not laid out: their place is not to be believed.
            if !slot.overlay.is_mapped() {
                return None;
            }
            let b = slot.overlay.compute_bounds(&self.list)?;
            if b.height() <= 0.0 {
                return None;
            }
            let (top, bottom) = (
                f64::from(b.y()) - 12.0,
                f64::from(b.y() + b.height()) + 12.0,
            );
            (slot.index.get() >= 0 && top <= line && line < bottom).then(|| slot.index.get() + 1)
        });
        if let Some(page) = under {
            return page.clamp(1, self.pages());
        }
        // Rows not drawn yet: guess from how far down the document the window is.
        let (value, upper) = (adjustment.value(), adjustment.upper());
        // At the top it is the first page, however little has been laid out so far.
        if value <= 0.0 || upper <= 0.0 {
            return 1;
        }
        let ratio = (value + adjustment.page_size() / 3.0) / upper;
        ((ratio * f64::from(self.pages())).floor() as i32 + 1).clamp(1, self.pages())
    }

    pub fn toggle_sidebar(&self) {
        self.sidebar.set_reveal_child(!self.sidebar.reveals_child());
    }

    fn fill(&self) {
        let pages: Vec<String> = (0..self.pages()).map(|i| i.to_string()).collect();
        let refs: Vec<&str> = pages.iter().map(String::as_str).collect();
        let model = gtk::NoSelection::new(Some(gtk::StringList::new(&refs)));
        self.list.set_model(Some(&model));
    }

    /// Fits the pages to the window if its width changed enough to show.
    fn refit(self: &Rc<Self>) {
        let viewport = self.scroller.hadjustment().page_size();
        if viewport < 1.0 {
            return;
        }
        let base = (viewport - 2.0 * MARGIN)
            .clamp(*FIT.start(), *FIT.end())
            .round();
        if (base - self.base.get()).abs() < 4.0 {
            return;
        }
        self.base.set(base);
        self.relayout();
    }

    /// Sizes the pages again, after the zoom or the window's width changed. The rows stay, so
    /// the list keeps the place in the document.
    fn relayout(self: &Rc<Self>) {
        self.dismiss_popover();
        let slots: Vec<Rc<Slot>> = self.slots.borrow().values().cloned().collect();
        for slot in slots.iter().filter(|s| s.index.get() >= 0) {
            self.load_slot(slot);
        }
    }

    /// Makes the rows again (the pages are others), keeping the place as a share of the length.
    fn rebuild(&self) {
        let adjustment = self.scroller.vadjustment();
        let share = if adjustment.upper() > 0.0 {
            adjustment.value() / adjustment.upper()
        } else {
            0.0
        };
        self.dismiss_popover();
        self.fill();
        let scroller = self.scroller.clone();
        glib::idle_add_local_once(move || {
            let adjustment = scroller.vadjustment();
            adjustment.set_value(share * adjustment.upper());
        });
    }

    fn width(&self) -> i32 {
        (self.base.get() * self.zoom.get()).round() as i32
    }

    fn new_slot(self: &Rc<Self>) -> Rc<Slot> {
        let picture = gtk::Picture::new();
        picture.add_css_class("vista-page");
        picture.set_can_shrink(false);
        picture.set_content_fit(gtk::ContentFit::Fill);
        let index = Rc::new(Cell::new(-1));
        let marks = gtk::DrawingArea::new();
        let weak = Rc::downgrade(self);
        let drawn = index.clone();
        marks.set_draw_func(move |_, cr, w, h| {
            if let Some(this) = weak.upgrade() {
                this.paint_marks(drawn.get(), cr, w, h);
            }
        });
        let overlay = gtk::Overlay::new();
        overlay.add_css_class("vista-slot");
        overlay.set_halign(gtk::Align::Center);
        overlay.set_child(Some(&picture));
        overlay.add_overlay(&marks);
        let weak = Rc::downgrade(self);
        overlay.connect_map(move |_| {
            if let Some(this) = weak.upgrade() {
                this.draw_soon();
            }
        });
        let slot = Rc::new(Slot {
            drawn: Cell::new(false),
            overlay,
            picture,
            marks,
            index,
            points: Cell::new((0.0, 0.0)),
        });
        self.attach_gestures(&slot);
        slot
    }

    fn slot_of(&self, item: &gtk::ListItem) -> Option<Rc<Slot>> {
        let overlay = item.child().and_downcast::<gtk::Overlay>()?;
        self.slots.borrow().get(&overlay).cloned()
    }

    fn factory(self: &Rc<Self>) {
        let factory = gtk::SignalListItemFactory::new();
        let weak = Rc::downgrade(self);
        factory.connect_setup(move |_, item| {
            let (Some(this), Some(item)) = (weak.upgrade(), item.downcast_ref::<gtk::ListItem>())
            else {
                return;
            };
            let slot = this.new_slot();
            // Pages are not for focusing or selecting: a row that took the focus would be
            // scrolled to whenever the focus came back (after a pop-up closed, say).
            item.set_focusable(false);
            item.set_selectable(false);
            item.set_activatable(false);
            item.set_child(Some(&slot.overlay));
            this.slots.borrow_mut().insert(slot.overlay.clone(), slot);
        });
        let weak = Rc::downgrade(self);
        factory.connect_bind(move |_, item| {
            let (Some(this), Some(item)) = (weak.upgrade(), item.downcast_ref::<gtk::ListItem>())
            else {
                return;
            };
            let (Some(slot), Some(index)) = (
                this.slot_of(item),
                item.item()
                    .and_downcast::<gtk::StringObject>()
                    .and_then(|s| s.string().parse::<i32>().ok()),
            ) else {
                return;
            };
            slot.index.set(index);
            this.load_slot(&slot);
        });
        let weak = Rc::downgrade(self);
        factory.connect_unbind(move |_, item| {
            let (Some(this), Some(item)) = (weak.upgrade(), item.downcast_ref::<gtk::ListItem>())
            else {
                return;
            };
            if let Some(slot) = this.slot_of(item) {
                slot.index.set(-1);
                slot.drawn.set(false);
                slot.picture.set_paintable(None::<&gdk::Paintable>);
                this.dismiss_popover();
            }
        });
        let weak = Rc::downgrade(self);
        factory.connect_teardown(move |_, item| {
            if let (Some(this), Some(overlay)) = (
                weak.upgrade(),
                item.downcast_ref::<gtk::ListItem>()
                    .and_then(|i| i.child())
                    .and_downcast::<gtk::Overlay>(),
            ) {
                this.slots.borrow_mut().remove(&overlay);
            }
        });
        self.list.set_factory(Some(&factory));
    }

    /// Sizes a row for its page and draws the page once the row is on screen.
    fn load_slot(self: &Rc<Self>, slot: &Slot) {
        let index = slot.index.get();
        let width = self.width();
        let Some(page) = self.document.borrow().page(index) else {
            return;
        };
        let size = page.size();
        slot.points.set(size);
        let Some((w, h)) = page_shape(size.0, size.1, width) else {
            slot.picture.set_size_request(width, width * 4 / 3);
            return;
        };
        slot.picture.set_size_request(w, h);
        slot.marks.queue_draw();
        let scale = slot.picture.scale_factor().max(1);
        let cached = self.cache.borrow().get(&(index, w * scale)).cloned();
        slot.drawn.set(cached.is_some());
        if let Some(texture) = cached {
            slot.picture
                .set_paintable(Some(&sharp::at_scale(&texture, scale)));
        } else {
            // A picture at another size would hold the row at that size until it is redrawn.
            if slot
                .picture
                .paintable()
                .is_some_and(|p| p.intrinsic_width() != w)
            {
                slot.picture.set_paintable(None::<&gdk::Paintable>);
            }
            self.draw_soon();
        }
    }

    fn draw_soon(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.drawing
            .run(move || weak.upgrade().is_some_and(|this| this.draw_next()));
    }

    /// The pages on screen, from 0.
    fn showing(&self) -> Vec<i32> {
        let height = self.scroller.vadjustment().page_size() as f32;
        self.slots
            .borrow()
            .values()
            .filter(|slot| slot.index.get() >= 0 && slot.overlay.is_mapped())
            .filter(|slot| {
                slot.overlay
                    .compute_bounds(&self.list)
                    .is_some_and(|b| b.y() < height && b.y() + b.height() > 0.0)
            })
            .map(|slot| slot.index.get())
            .collect()
    }

    /// Draws the page most worth drawing and gives back the pictures of the pages far away.
    /// `false` when there was nothing to draw.
    fn draw_next(&self) -> bool {
        let showing = self.showing();
        let slots: Vec<Rc<Slot>> = self.slots.borrow().values().cloned().collect();
        let mut undrawn = Vec::new();
        for slot in slots.iter().filter(|s| s.index.get() >= 0) {
            if !lazy::keep(slot.index.get(), &showing) {
                slot.picture.set_paintable(None::<&gdk::Paintable>);
                slot.drawn.set(false);
            } else if !slot.drawn.get() {
                undrawn.push(slot.index.get());
            }
        }
        let Some(index) = lazy::next(&showing, &undrawn) else {
            return false;
        };
        for slot in slots.iter().filter(|s| s.index.get() == index) {
            // Once only, so that a page that cannot be drawn is not asked for over and over.
            slot.drawn.set(true);
            let (w, scale) = (
                slot.picture.width_request(),
                slot.picture.scale_factor().max(1),
            );
            let cached = self.cache.borrow().get(&(index, w * scale)).cloned();
            if let Some(texture) = cached.or_else(|| self.draw(index, w, scale)) {
                slot.picture
                    .set_paintable(Some(&sharp::at_scale(&texture, scale)));
            }
        }
        true
    }

    fn draw(&self, index: i32, width: i32, scale: i32) -> Option<gdk::Texture> {
        let page = self.document.borrow().page(index)?;
        let texture = render(&page, width * scale)?;
        let mut cache = self.cache.borrow_mut();
        if cache.len() >= 16 {
            cache.clear();
        }
        cache.insert((index, width * scale), texture.clone());
        Some(texture)
    }

    /// A page as a picture `width` pixels wide, for the strip beside the pages.
    pub fn thumbnail(&self, index: i32, width: i32) -> Option<gdk::Texture> {
        render(&self.document.borrow().page(index)?, width)
    }

    /// The size a page takes in the strip at `width`.
    pub fn thumbnail_shape(&self, index: i32, width: i32) -> Option<(i32, i32)> {
        let (pw, ph) = self.document.borrow().page(index)?.size();
        page_shape(pw, ph, width)
    }

    /// Draws a page again (after it was marked up) if it is on screen.
    pub(crate) fn refresh_page(self: &Rc<Self>, index: i32) {
        self.cache
            .borrow_mut()
            .retain(|(page, _), _| *page != index);
        let slots: Vec<Rc<Slot>> = self.slots.borrow().values().cloned().collect();
        for slot in slots.iter().filter(|s| s.index.get() == index) {
            self.load_slot(slot);
        }
        if let Some(thumbs) = self.thumbs.get() {
            thumbs.refresh(index);
        }
    }

    /// Asks every page on screen to paint its marks again.
    pub(crate) fn redraw_marks(&self) {
        for slot in self.slots.borrow().values() {
            slot.marks.queue_draw();
        }
    }

    // ----- zoom and scrolling --------------------------------------------------------------

    pub fn zoom_in(self: &Rc<Self>) {
        self.set_zoom(self.zoom.get() * 1.25);
    }

    pub fn zoom_out(self: &Rc<Self>) {
        self.set_zoom(self.zoom.get() * 0.8);
    }

    pub fn reset_zoom(self: &Rc<Self>) {
        self.set_zoom(1.0);
    }

    fn set_zoom(self: &Rc<Self>, zoom: f64) {
        let zoom = zoom.clamp(MIN, MAX);
        if (zoom - self.zoom.get()).abs() < 1e-6 {
            return;
        }
        self.zoom.set(zoom);
        self.relayout();
    }

    pub fn scroll_pages(&self, pages: f64) {
        let adjustment = self.scroller.vadjustment();
        adjustment.set_value(adjustment.value() + pages * adjustment.page_size() * 0.9);
    }

    /// Scrolls to `y` points down `page` (from 0), leaving `lead` pixels above it. Rows are made
    /// as they are needed, so the row is asked for first and found a moment later.
    pub fn goto(self: &Rc<Self>, page: i32, y: f64, lead: f64) {
        let page = page.clamp(0, self.pages() - 1);
        self.list
            .scroll_to(page as u32, gtk::ListScrollFlags::NONE, None);
        self.settle(page, y, lead, 0);
    }

    fn settle(self: &Rc<Self>, page: i32, y: f64, lead: f64, tries: u32) {
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(Duration::from_millis(25), move || {
            let Some(this) = weak.upgrade() else { return };
            let slot = this
                .slots
                .borrow()
                .values()
                .find(|s| s.index.get() == page)
                .cloned();
            // Where the page is in the window (the list is drawn relative to what is in view).
            let bounds = slot
                .as_ref()
                .and_then(|s| s.overlay.compute_bounds(&this.list));
            match (slot, bounds) {
                (Some(slot), Some(bounds)) => {
                    let adjustment = this.scroller.vadjustment();
                    let off = f64::from(bounds.y()) + y * slot.scale() - lead;
                    // The rows not yet measured are guessed at: go again until it holds still.
                    let target = (adjustment.value() + off).clamp(0.0, adjustment.upper());
                    if (target - adjustment.value()).abs() > 1.5 {
                        adjustment.set_value(target);
                        if tries < 30 {
                            this.settle(page, y, lead, tries + 1);
                        }
                    } else {
                        this.page_moved();
                    }
                }
                _ if tries < 20 => this.settle(page, y, lead, tries + 1),
                _ => {}
            }
        });
    }

    // ----- what is drawn over a page --------------------------------------------------------

    fn paint_marks(&self, index: i32, cr: &cairo::Context, _w: i32, _h: i32) {
        if index < 0 {
            return;
        }
        let Some(slot) = self
            .slots
            .borrow()
            .values()
            .find(|s| s.index.get() == index)
            .cloned()
        else {
            return;
        };
        let scale = slot.scale();
        let fill = |r: &Rect, (red, green, blue, alpha): (f64, f64, f64, f64)| {
            cr.set_source_rgba(red, green, blue, alpha);
            cr.rectangle(
                r.x1 * scale,
                r.y1 * scale,
                r.width() * scale,
                r.height() * scale,
            );
            let _ = cr.fill();
        };
        {
            let find = self.find.borrow();
            let current = find.current();
            for (at, hit) in find
                .hits
                .iter()
                .enumerate()
                .filter(|(_, h)| h.page == index)
            {
                let colour = if Some(at) == current {
                    (1.0, 0.55, 0.0, 0.55)
                } else {
                    (1.0, 0.85, 0.0, 0.4)
                };
                fill(&hit.rect, colour);
            }
        }
        if let Some(selection) = self.selection.borrow().as_ref().filter(|s| s.page == index) {
            for line in &selection.lines {
                fill(line, (0.15, 0.45, 0.95, 0.3));
            }
        }
    }

    // ----- saving ---------------------------------------------------------------------------

    pub fn is_modified(&self) -> bool {
        !self.log.borrow().is_empty() || !self.snapshots.borrow().is_empty()
    }

    pub fn can_undo(&self) -> bool {
        self.is_modified()
    }

    /// The changes are written somewhere else, or thrown away: nothing is left to save here.
    pub fn forget_changes(&self) {
        self.log.borrow_mut().clear();
        self.snapshots.borrow_mut().clear();
        self.notify();
    }

    /// Takes back the last mark or note, or else the last change of pages.
    pub fn undo(self: &Rc<Self>) {
        let last = self.log.borrow_mut().pop();
        if let Some((index, annot)) = last {
            if let Some(page) = self.document.borrow().page(index) {
                page.remove_annot(&annot);
            }
            self.refresh_page(index);
            self.notify();
            return;
        }
        let bytes = self.snapshots.borrow_mut().pop();
        if let Some(bytes) = bytes {
            if let Ok(document) = document_from(bytes) {
                self.replace_document(document);
            }
            self.notify();
        }
    }

    /// Writes the document, with what was added, to `path`.
    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        markup::save(&self.document.borrow(), path)
    }

    /// Reads the document again from `path` after it was saved there, so that what is on screen
    /// is the file as it is now.
    pub fn reload(self: &Rc<Self>, path: &Path) -> bool {
        let uri = gio::File::for_path(path).uri();
        let Ok(document) = poppler::Document::from_file(&uri, None) else {
            return false;
        };
        if document.n_pages() < 1 {
            return false;
        }
        self.log.borrow_mut().clear();
        self.snapshots.borrow_mut().clear();
        self.replace_document(document);
        self.notify();
        true
    }

    /// Shows another document in place of this one, keeping the place in it as well as can be.
    pub(crate) fn replace_document(self: &Rc<Self>, document: poppler::Document) {
        let pages = document.n_pages();
        *self.document.borrow_mut() = document;
        self.log.borrow_mut().clear();
        self.cache.borrow_mut().clear();
        *self.selection.borrow_mut() = None;
        // Which page is in view has to be told again once the new pages are in place.
        self.last_page.set(0);
        self.dismiss_popover();
        // Results found in the old pages mean nothing in the new ones.
        self.search(&self.find_ui.entry.text());
        if let Some(thumbs) = self.thumbs.get() {
            thumbs.reset(pages);
        }
        self.rebuild();
    }
}

/// A page drawn on white, `width` pixels wide.
fn render(page: &poppler::Page, width: i32) -> Option<gdk::Texture> {
    let (pw, ph) = page.size();
    let (w, h) = page_shape(pw, ph, width)?;
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).ok()?;
    {
        let cr = cairo::Context::new(&surface).ok()?;
        cr.set_source_rgb(1.0, 1.0, 1.0);
        cr.paint().ok()?;
        cr.scale(f64::from(w) / pw, f64::from(h) / ph);
        page.render(&cr);
    }
    let stride = surface.stride() as usize;
    let data = surface.data().ok()?;
    let bytes = glib::Bytes::from(&*data);
    Some(
        gdk::MemoryTexture::new(
            w,
            h,
            gdk::MemoryFormat::B8g8r8a8Premultiplied,
            &bytes,
            stride,
        )
        .upcast(),
    )
}

/// The size of a page of `pw` by `ph` points drawn `width` pixels wide, or `None` when the page
/// is degenerate or would take too much memory.
pub fn page_shape(pw: f64, ph: f64, width: i32) -> Option<(i32, i32)> {
    if !(pw.is_finite() && ph.is_finite()) || pw < 1.0 || ph < 1.0 || width < 1 {
        return None;
    }
    let aspect = ph / pw;
    if !(1.0 / MAX_ASPECT..=MAX_ASPECT).contains(&aspect) {
        return None;
    }
    let height = (f64::from(width) * aspect).ceil();
    if height < 1.0 || i64::from(width) * height as i64 > MAX_PIXELS {
        return None;
    }
    Some((width, height as i32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_letter_page() {
        assert_eq!(page_shape(612.0, 792.0, 820), Some((820, 1062)));
    }

    #[test]
    fn degenerate_pages_are_refused() {
        assert_eq!(page_shape(0.0, 792.0, 820), None);
        assert_eq!(page_shape(f64::NAN, 792.0, 820), None);
        assert_eq!(page_shape(612.0, f64::INFINITY, 820), None);
        assert_eq!(page_shape(10.0, 5000.0, 820), None);
        assert_eq!(page_shape(5000.0, 10.0, 820), None);
        assert_eq!(page_shape(612.0, 792.0, 0), None);
    }

    #[test]
    fn a_huge_render_is_refused() {
        assert_eq!(page_shape(612.0, 792.0, 8000), None);
    }
}
