//! The strip of small pages beside a PDF: one picture and a number for each page, the one in
//! view selected, a click to go there.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use ndl::gtk::{self, gdk, glib, prelude::*};
use nodalia_gtk as ndl;

use crate::pdf::PdfView;

/// How wide a small page is drawn.
const WIDTH: i32 = 132;
/// Small pages kept drawn: each is a few hundred kilobytes at most.
const KEPT: usize = 120;

pub struct Thumbs {
    pub widget: gtk::ScrolledWindow,
    list: gtk::ListView,
    selection: gtk::SingleSelection,
    /// Set while the strip follows the pages, so that following is not taken for a click.
    following: Cell<bool>,
    cache: RefCell<HashMap<i32, gdk::Texture>>,
    /// The pictures showing a page now, by page.
    shown: RefCell<HashMap<i32, glib::WeakRef<gtk::Picture>>>,
    view: Weak<PdfView>,
}

impl Thumbs {
    pub fn new(view: &Rc<PdfView>) -> Rc<Self> {
        let pages: Vec<String> = (0..view.pages()).map(|i| i.to_string()).collect();
        let refs: Vec<&str> = pages.iter().map(String::as_str).collect();
        let selection = gtk::SingleSelection::new(Some(gtk::StringList::new(&refs)));
        let list = gtk::ListView::new(Some(selection.clone()), None::<gtk::ListItemFactory>);
        list.add_css_class("vista-thumbs");
        list.set_single_click_activate(true);
        let widget = gtk::ScrolledWindow::new();
        widget.set_child(Some(&list));
        widget.set_hscrollbar_policy(gtk::PolicyType::Never);
        widget.set_width_request(WIDTH + 36);
        widget.set_vexpand(true);
        let this = Rc::new(Self {
            widget,
            list,
            selection,
            following: Cell::new(false),
            cache: RefCell::new(HashMap::new()),
            shown: RefCell::new(HashMap::new()),
            view: Rc::downgrade(view),
        });
        this.factory();
        let weak = Rc::downgrade(&this);
        this.list.connect_activate(move |_, position| {
            let Some(this) = weak.upgrade() else { return };
            if this.following.get() {
                return;
            }
            if let Some(view) = this.view.upgrade() {
                view.goto(position as i32, 0.0, 12.0);
            }
        });
        this
    }

    /// Selects the page in view (from 1) and brings it into the strip.
    pub fn select(&self, page: i32) {
        let position = (page - 1).max(0) as u32;
        if self.selection.selected() == position {
            return;
        }
        self.following.set(true);
        self.selection.set_selected(position);
        self.list
            .scroll_to(position, gtk::ListScrollFlags::NONE, None);
        self.following.set(false);
    }

    fn factory(self: &Rc<Self>) {
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(|_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let picture = gtk::Picture::new();
            picture.add_css_class("vista-thumb");
            picture.set_can_shrink(false);
            picture.set_content_fit(gtk::ContentFit::Fill);
            picture.set_halign(gtk::Align::Center);
            let number = gtk::Label::new(None);
            number.add_css_class("caption");
            let column = gtk::Box::new(gtk::Orientation::Vertical, 4);
            column.set_margin_top(6);
            column.set_margin_bottom(6);
            column.append(&picture);
            column.append(&number);
            item.set_child(Some(&column));
        });
        let weak = Rc::downgrade(self);
        factory.connect_bind(move |_, item| {
            let (Some(this), Some(item)) = (weak.upgrade(), item.downcast_ref::<gtk::ListItem>())
            else {
                return;
            };
            let Some((picture, number, index)) = parts(item) else {
                return;
            };
            number.set_text(&(index + 1).to_string());
            this.shown.borrow_mut().insert(index, picture.downgrade());
            this.paint(&picture, index);
        });
        let weak = Rc::downgrade(self);
        factory.connect_unbind(move |_, item| {
            let (Some(this), Some(item)) = (weak.upgrade(), item.downcast_ref::<gtk::ListItem>())
            else {
                return;
            };
            if let Some((picture, _, index)) = parts(item) {
                picture.set_paintable(None::<&gdk::Paintable>);
                this.shown.borrow_mut().remove(&index);
            }
        });
        self.list.set_factory(Some(&factory));
    }

    fn paint(self: &Rc<Self>, picture: &gtk::Picture, index: i32) {
        let Some(view) = self.view.upgrade() else {
            return;
        };
        let (w, h) = view
            .thumbnail_shape(index, WIDTH)
            .unwrap_or((WIDTH, WIDTH * 4 / 3));
        picture.set_size_request(w, h);
        if let Some(texture) = self.cache.borrow().get(&index) {
            picture.set_paintable(Some(texture));
            return;
        }
        let (weak, picture) = (Rc::downgrade(self), picture.downgrade());
        glib::idle_add_local_once(move || {
            let (Some(this), Some(picture)) = (weak.upgrade(), picture.upgrade()) else {
                return;
            };
            // The row may have been given to another page since.
            let still = this
                .shown
                .borrow()
                .get(&index)
                .and_then(glib::WeakRef::upgrade)
                .is_some_and(|p| p == picture);
            let Some(view) = this.view.upgrade() else {
                return;
            };
            if !still {
                return;
            }
            let scale = picture.scale_factor().max(1);
            if let Some(texture) = view.thumbnail(index, WIDTH * scale) {
                let mut cache = this.cache.borrow_mut();
                if cache.len() >= KEPT {
                    cache.clear();
                }
                cache.insert(index, texture.clone());
                picture.set_paintable(Some(&texture));
            }
        });
    }

    /// A page changed (it was marked up): draw its small picture again.
    pub fn refresh(self: &Rc<Self>, index: i32) {
        self.cache.borrow_mut().remove(&index);
        let picture = self
            .shown
            .borrow()
            .get(&index)
            .and_then(glib::WeakRef::upgrade);
        if let Some(picture) = picture {
            self.paint(&picture, index);
        }
    }

    pub fn refresh_all(self: &Rc<Self>) {
        self.cache.borrow_mut().clear();
        let shown: Vec<i32> = self.shown.borrow().keys().copied().collect();
        for index in shown {
            self.refresh(index);
        }
    }
}

/// The picture, the number and the page of a row of the strip.
fn parts(item: &gtk::ListItem) -> Option<(gtk::Picture, gtk::Label, i32)> {
    let column = item.child().and_downcast::<gtk::Box>()?;
    let picture = column.first_child().and_downcast::<gtk::Picture>()?;
    let number = column.last_child().and_downcast::<gtk::Label>()?;
    let index = item
        .item()
        .and_downcast::<gtk::StringObject>()?
        .string()
        .parse::<i32>()
        .ok()?;
    Some((picture, number, index))
}
