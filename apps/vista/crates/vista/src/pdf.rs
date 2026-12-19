//! PDF documents: every page in one scrolling column, drawn as it comes into view.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use ndl::gtk::{self, cairo, gdk, glib, prelude::*};
use nodalia_gtk as ndl;

/// Logical width of a page at zoom 1.
const BASE_WIDTH: f64 = 820.0;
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

pub struct PdfView {
    pub widget: gtk::ScrolledWindow,
    document: poppler::Document,
    list: gtk::ListView,
    zoom: Cell<f64>,
    /// Pages already drawn, by page and pixel width. Small: a page is megabytes.
    cache: RefCell<HashMap<(i32, i32), gdk::Texture>>,
}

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
        let widget = gtk::ScrolledWindow::new();
        widget.set_child(Some(&list));
        widget.set_hexpand(true);
        widget.set_vexpand(true);
        widget.set_hscrollbar_policy(gtk::PolicyType::Automatic);
        let this = Rc::new(Self {
            widget,
            document,
            list,
            zoom: Cell::new(1.0),
            cache: RefCell::new(HashMap::new()),
        });
        this.factory();
        this.fill();
        this
    }

    pub fn pages(&self) -> i32 {
        self.document.n_pages()
    }

    /// The page at the top of the window, from 1.
    pub fn current_page(&self) -> i32 {
        let adjustment = self.widget.vadjustment();
        let (value, upper) = (adjustment.value(), adjustment.upper());
        if upper <= 0.0 {
            return 1;
        }
        let ratio = (value + adjustment.page_size() / 3.0) / upper;
        ((ratio * f64::from(self.pages())).floor() as i32 + 1).clamp(1, self.pages())
    }

    fn fill(&self) {
        let pages: Vec<String> = (0..self.pages()).map(|i| i.to_string()).collect();
        let refs: Vec<&str> = pages.iter().map(String::as_str).collect();
        let model = gtk::NoSelection::new(Some(gtk::StringList::new(&refs)));
        self.list.set_model(Some(&model));
    }

    fn width(&self) -> i32 {
        (BASE_WIDTH * self.zoom.get()).round() as i32
    }

    fn factory(self: &Rc<Self>) {
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(|_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let picture = gtk::Picture::new();
            picture.add_css_class("vista-page");
            picture.set_halign(gtk::Align::Center);
            picture.set_can_shrink(false);
            picture.set_content_fit(gtk::ContentFit::Fill);
            item.set_child(Some(&picture));
        });
        let weak = Rc::downgrade(self);
        factory.connect_bind(move |_, item| {
            let (Some(this), Some(item)) = (weak.upgrade(), item.downcast_ref::<gtk::ListItem>())
            else {
                return;
            };
            let Some(picture) = item.child().and_downcast::<gtk::Picture>() else {
                return;
            };
            let Some(index) = item
                .item()
                .and_downcast::<gtk::StringObject>()
                .and_then(|s| s.string().parse::<i32>().ok())
            else {
                return;
            };
            let width = this.width();
            let Some((w, h)) = this.shape(index, width) else {
                picture.set_size_request(width, width * 4 / 3);
                return;
            };
            picture.set_size_request(w, h);
            let scale = picture.scale_factor().max(1);
            if let Some(texture) = this.cache.borrow().get(&(index, w * scale)) {
                picture.set_paintable(Some(texture));
                return;
            }
            // Drawn after the row is on screen, so scrolling stays smooth.
            let (weak, picture) = (Rc::downgrade(&this), picture.downgrade());
            glib::idle_add_local_once(move || {
                let (Some(this), Some(picture)) = (weak.upgrade(), picture.upgrade()) else {
                    return;
                };
                // The row may have been given to another page, or the zoom may have changed.
                if picture.width_request() != w {
                    return;
                }
                if let Some(texture) = this.draw(index, w, scale) {
                    picture.set_paintable(Some(&texture));
                }
            });
        });
        factory.connect_unbind(|_, item| {
            if let Some(picture) = item
                .downcast_ref::<gtk::ListItem>()
                .and_then(|i| i.child())
                .and_downcast::<gtk::Picture>()
            {
                picture.set_paintable(None::<&gdk::Paintable>);
            }
        });
        self.list.set_factory(Some(&factory));
    }

    /// The size a page takes at `width`, or `None` for one that cannot be drawn.
    fn shape(&self, index: i32, width: i32) -> Option<(i32, i32)> {
        let (pw, ph) = self.document.page(index)?.size();
        page_shape(pw, ph, width)
    }

    fn draw(&self, index: i32, width: i32, scale: i32) -> Option<gdk::Texture> {
        let page = self.document.page(index)?;
        let (pw, ph) = page.size();
        let (w, h) = page_shape(pw, ph, width * scale)?;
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
        let texture: gdk::Texture = gdk::MemoryTexture::new(
            w,
            h,
            gdk::MemoryFormat::B8g8r8a8Premultiplied,
            &bytes,
            stride,
        )
        .upcast();
        let mut cache = self.cache.borrow_mut();
        if cache.len() >= 16 {
            cache.clear();
        }
        cache.insert((index, width * scale), texture.clone());
        Some(texture)
    }

    pub fn zoom_in(&self) {
        self.set_zoom(self.zoom.get() * 1.25);
    }

    pub fn zoom_out(&self) {
        self.set_zoom(self.zoom.get() * 0.8);
    }

    pub fn reset_zoom(&self) {
        self.set_zoom(1.0);
    }

    fn set_zoom(&self, zoom: f64) {
        let zoom = zoom.clamp(MIN, MAX);
        if (zoom - self.zoom.get()).abs() < 1e-6 {
            return;
        }
        // Keep the place in the document: the position as a share of its length.
        let adjustment = self.widget.vadjustment();
        let share = if adjustment.upper() > 0.0 {
            adjustment.value() / adjustment.upper()
        } else {
            0.0
        };
        self.zoom.set(zoom);
        self.fill();
        let scroller = self.widget.clone();
        glib::idle_add_local_once(move || {
            let adjustment = scroller.vadjustment();
            adjustment.set_value(share * adjustment.upper());
        });
    }

    pub fn scroll_pages(&self, pages: f64) {
        let adjustment = self.widget.vadjustment();
        adjustment.set_value(adjustment.value() + pages * adjustment.page_size() * 0.9);
    }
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
