//! The strip of small pages beside a PDF: one picture and a number for each page, the one in
//! view selected, a click to go there.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use ndl::gtk::{self, gdk, glib, prelude::*};
use nodalia_gtk as ndl;
use vista_core::lazy;

use crate::pdf::PdfView;
use crate::pdf_pages::page_menu;
use crate::sharp;
use crate::turns::Turns;

/// How wide a small page is drawn.
const WIDTH: i32 = 132;
/// Small pages kept drawn: each is a few hundred kilobytes at most.
const KEPT: usize = 120;

pub struct Thumbs {
    pub widget: gtk::ScrolledWindow,
    list: gtk::ListView,
    selection: gtk::SingleSelection,
    model: gtk::StringList,
    /// Set while the strip follows the pages, so that following is not taken for a click.
    following: Cell<bool>,
    /// The small pages drawn so far; `None` for one that could not be drawn.
    cache: RefCell<HashMap<i32, Option<gdk::Texture>>>,
    /// Draws the small pages in view, one for each turn of the main loop.
    drawing: Turns,
    /// The pictures showing a page now, by page.
    shown: RefCell<HashMap<i32, glib::WeakRef<gtk::Picture>>>,
    view: Weak<PdfView>,
}

impl Thumbs {
    pub fn new(view: &Rc<PdfView>) -> Rc<Self> {
        let pages: Vec<String> = (0..view.pages()).map(|i| i.to_string()).collect();
        let refs: Vec<&str> = pages.iter().map(String::as_str).collect();
        let model = gtk::StringList::new(&refs);
        let selection = gtk::SingleSelection::new(Some(model.clone()));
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
            model,
            following: Cell::new(false),
            cache: RefCell::new(HashMap::new()),
            drawing: Turns::default(),
            shown: RefCell::new(HashMap::new()),
            view: Rc::downgrade(view),
        });
        this.factory();
        let adjustment = this.widget.vadjustment();
        let weak = Rc::downgrade(&this);
        adjustment.connect_value_changed(move |_| {
            if let Some(this) = weak.upgrade() {
                this.draw_soon();
            }
        });
        let weak = Rc::downgrade(&this);
        adjustment.connect_changed(move |_| {
            if let Some(this) = weak.upgrade() {
                this.draw_soon();
            }
        });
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

    /// The strip has `pages` small pages now (the document changed).
    pub fn reset(self: &Rc<Self>, pages: i32) {
        self.cache.borrow_mut().clear();
        let numbers: Vec<String> = (0..pages).map(|i| i.to_string()).collect();
        let refs: Vec<&str> = numbers.iter().map(String::as_str).collect();
        self.following.set(true);
        self.model.splice(0, self.model.n_items(), &refs);
        self.following.set(false);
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
        let weak = Rc::downgrade(self);
        factory.connect_setup(move |_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let picture = gtk::Picture::new();
            picture.add_css_class("vista-thumb");
            picture.set_can_shrink(false);
            picture.set_content_fit(gtk::ContentFit::Fill);
            picture.set_halign(gtk::Align::Center);
            let weak = weak.clone();
            picture.connect_map(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.draw_soon();
                }
            });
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
        factory.connect_setup(move |_, item| {
            if let (Some(this), Some(item)) = (weak.upgrade(), item.downcast_ref::<gtk::ListItem>())
            {
                this.gestures(item);
            }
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
                // The page may already be shown by another row (the strip was rebuilt).
                let mut shown = this.shown.borrow_mut();
                if shown
                    .get(&index)
                    .and_then(glib::WeakRef::upgrade)
                    .is_none_or(|p| p == picture)
                {
                    shown.remove(&index);
                }
            }
        });
        self.list.set_factory(Some(&factory));
    }

    /// Right click for the page menu, and drag to move the page.
    fn gestures(self: &Rc<Self>, item: &gtk::ListItem) {
        let Some(column) = item.child() else { return };
        let page_of = {
            let column = column.clone();
            move || -> Option<i32> {
                let label = column.last_child().and_downcast::<gtk::Label>()?;
                Some(label.text().parse::<i32>().ok()? - 1)
            }
        };

        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_SECONDARY);
        let (weak, widget, page) = (Rc::downgrade(self), column.clone(), page_of.clone());
        click.connect_pressed(move |_, _, x, y| {
            let (Some(this), Some(index)) = (weak.upgrade(), page()) else {
                return;
            };
            if let Some(view) = this.view.upgrade() {
                view.goto(index, 0.0, 12.0);
            }
            let popover = gtk::PopoverMenu::from_model(Some(&page_menu()));
            ndl::menu_rows(&popover);
            popover.set_parent(&widget);
            popover.set_has_arrow(false);
            popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
            popover.connect_closed(|popover| {
                let popover = popover.clone();
                glib::idle_add_local_once(move || popover.unparent());
            });
            popover.popup();
        });
        column.add_controller(click);

        let drag = gtk::DragSource::new();
        drag.set_actions(gdk::DragAction::MOVE);
        let page = page_of.clone();
        drag.connect_prepare(move |_, _, _| {
            page().map(|index| gdk::ContentProvider::for_value(&index.to_value()))
        });
        let widget = column.clone();
        drag.connect_drag_begin(move |source, _| {
            let paintable = gtk::WidgetPaintable::new(Some(&widget));
            source.set_icon(Some(&paintable), 0, 0);
        });
        column.add_controller(drag);

        let target = gtk::DropTarget::new(i32::static_type(), gdk::DragAction::MOVE);
        let (weak, page) = (Rc::downgrade(self), page_of);
        target.connect_drop(move |_, value, _, _| {
            let (Some(this), Some(to), Ok(from)) = (weak.upgrade(), page(), value.get::<i32>())
            else {
                return false;
            };
            let Some(view) = this.view.upgrade() else {
                return false;
            };
            // Out of the signal first: the strip is rebuilt by the change.
            glib::idle_add_local_once(move || {
                view.attempt(|v| v.move_page(from.max(0) as usize, to.max(0) as usize));
            });
            true
        });
        column.add_controller(target);
    }

    fn paint(self: &Rc<Self>, picture: &gtk::Picture, index: i32) {
        let Some(view) = self.view.upgrade() else {
            return;
        };
        let (w, h) = view
            .thumbnail_shape(index, WIDTH)
            .unwrap_or((WIDTH, WIDTH * 4 / 3));
        picture.set_size_request(w, h);
        let cached = self.cache.borrow().get(&index).cloned().flatten();
        picture.set_paintable(
            cached
                .as_ref()
                .map(|t| sharp::at_scale(t, picture.scale_factor()))
                .as_ref(),
        );
        if cached.is_none() {
            self.draw_soon();
        }
    }

    fn draw_soon(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.drawing
            .run(move || weak.upgrade().is_some_and(|this| this.draw_next()));
    }

    /// Draws the small page most worth drawing. `false` when there was nothing to draw.
    fn draw_next(&self) -> bool {
        let Some(view) = self.view.upgrade() else {
            return false;
        };
        let height = self.widget.vadjustment().page_size() as f32;
        let pictures: Vec<(i32, gtk::Picture)> = self
            .shown
            .borrow()
            .iter()
            .filter_map(|(&page, picture)| Some((page, picture.upgrade()?)))
            .collect();
        let showing: Vec<i32> = pictures
            .iter()
            .filter(|(_, picture)| picture.is_mapped())
            .filter(|(_, picture)| {
                picture
                    .compute_bounds(&self.list)
                    .is_some_and(|b| b.y() < height && b.y() + b.height() > 0.0)
            })
            .map(|(page, _)| *page)
            .collect();
        let undrawn: Vec<i32> = pictures
            .iter()
            .filter(|(page, picture)| {
                picture.paintable().is_none() && !self.cache.borrow().contains_key(page)
            })
            .map(|(page, _)| *page)
            .collect();
        let Some(index) = lazy::next(&showing, &undrawn) else {
            return false;
        };
        let Some((_, picture)) = pictures.iter().find(|(page, _)| *page == index) else {
            return false;
        };
        let scale = picture.scale_factor().max(1);
        let texture = view.thumbnail(index, WIDTH * scale);
        picture.set_paintable(texture.as_ref().map(|t| sharp::at_scale(t, scale)).as_ref());
        let mut cache = self.cache.borrow_mut();
        if cache.len() >= KEPT {
            cache.clear();
        }
        cache.insert(index, texture);
        true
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
