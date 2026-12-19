//! Photos and pictures: fit to the window, zoom, drag to pan.

use std::cell::Cell;
use std::rc::Rc;

use ndl::gtk::{self, gdk, glib, prelude::*};
use nodalia_gtk as ndl;

/// Zoom limits, as a multiple of the picture's own size.
const MIN: f64 = 0.05;
const MAX: f64 = 32.0;

pub struct ImageView {
    pub widget: gtk::ScrolledWindow,
    picture: gtk::Picture,
    size: (i32, i32),
    /// `None` fits the window; otherwise the multiple of the picture's own size.
    zoom: Cell<Option<f64>>,
}

impl ImageView {
    pub fn new(texture: &gdk::Texture) -> Rc<Self> {
        let picture = gtk::Picture::for_paintable(texture);
        picture.add_css_class("vista-image");
        picture.set_halign(gtk::Align::Center);
        picture.set_valign(gtk::Align::Center);
        let widget = gtk::ScrolledWindow::new();
        widget.add_css_class("vista-stage");
        widget.set_child(Some(&picture));
        widget.set_hexpand(true);
        widget.set_vexpand(true);
        let this = Rc::new(Self {
            widget,
            picture,
            size: (texture.width().max(1), texture.height().max(1)),
            zoom: Cell::new(None),
        });
        this.apply();
        this.controls();
        this
    }

    fn controls(self: &Rc<Self>) {
        // Ctrl + wheel zooms around the picture; the plain wheel scrolls it.
        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        wheel.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        wheel.connect_scroll(move |controller, _, dy| {
            let ctrl = controller
                .current_event_state()
                .contains(gdk::ModifierType::CONTROL_MASK);
            match (weak.upgrade(), ctrl) {
                (Some(this), true) => {
                    this.zoom_by(if dy < 0.0 { 1.15 } else { 1.0 / 1.15 });
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        });
        self.widget.add_controller(wheel);

        // Pinch on a touch screen or touch pad.
        let pinch = gtk::GestureZoom::new();
        let start = Rc::new(Cell::new(1.0));
        {
            let (weak, start) = (Rc::downgrade(self), start.clone());
            pinch.connect_begin(move |_, _| {
                if let Some(this) = weak.upgrade() {
                    start.set(this.current_zoom());
                }
            });
        }
        {
            let weak = Rc::downgrade(self);
            pinch.connect_scale_changed(move |_, scale| {
                if let Some(this) = weak.upgrade() {
                    this.set_zoom(start.get() * scale);
                }
            });
        }
        self.widget.add_controller(pinch);

        // Drag to move a zoomed picture.
        let drag = gtk::GestureDrag::new();
        let origin = Rc::new(Cell::new((0.0, 0.0)));
        {
            let (scroller, origin) = (self.widget.clone(), origin.clone());
            drag.connect_drag_begin(move |_, _, _| {
                origin.set((
                    scroller.hadjustment().value(),
                    scroller.vadjustment().value(),
                ));
            });
        }
        {
            let scroller = self.widget.clone();
            drag.connect_drag_update(move |_, dx, dy| {
                let (x, y) = origin.get();
                scroller.hadjustment().set_value(x - dx);
                scroller.vadjustment().set_value(y - dy);
            });
        }
        self.widget.add_controller(drag);

        // Double click toggles between fitting and the real size.
        let click = gtk::GestureClick::new();
        let weak = Rc::downgrade(self);
        click.connect_pressed(move |_, presses, _, _| {
            if presses == 2 {
                if let Some(this) = weak.upgrade() {
                    this.toggle();
                }
            }
        });
        self.widget.add_controller(click);
    }

    /// The zoom now showing, as a multiple of the picture's own size.
    fn current_zoom(&self) -> f64 {
        self.zoom.get().unwrap_or_else(|| {
            let (w, h) = (
                f64::from(self.widget.width().max(1)),
                f64::from(self.widget.height().max(1)),
            );
            (w / f64::from(self.size.0))
                .min(h / f64::from(self.size.1))
                .min(1.0)
        })
    }

    fn set_zoom(&self, zoom: f64) {
        self.zoom.set(Some(zoom.clamp(MIN, MAX)));
        self.apply();
    }

    fn zoom_by(&self, factor: f64) {
        self.set_zoom(self.current_zoom() * factor);
    }

    fn toggle(&self) {
        if self.zoom.get().is_some() {
            self.fit();
        } else {
            self.set_zoom(1.0);
        }
    }

    pub fn zoom_in(&self) {
        self.zoom_by(1.25);
    }

    pub fn zoom_out(&self) {
        self.zoom_by(0.8);
    }

    pub fn actual_size(&self) {
        self.set_zoom(1.0);
    }

    pub fn fit(&self) {
        self.zoom.set(None);
        self.apply();
    }

    fn apply(&self) {
        match self.zoom.get() {
            None => {
                self.picture.set_can_shrink(true);
                self.picture.set_content_fit(gtk::ContentFit::Contain);
                self.picture.set_size_request(-1, -1);
                self.picture.set_hexpand(true);
                self.picture.set_vexpand(true);
                self.picture.set_halign(gtk::Align::Fill);
                self.picture.set_valign(gtk::Align::Fill);
                self.widget
                    .set_policy(gtk::PolicyType::Never, gtk::PolicyType::Never);
            }
            Some(zoom) => {
                self.picture.set_can_shrink(false);
                self.picture.set_content_fit(gtk::ContentFit::Fill);
                self.picture.set_hexpand(false);
                self.picture.set_vexpand(false);
                self.picture.set_halign(gtk::Align::Center);
                self.picture.set_valign(gtk::Align::Center);
                self.picture.set_size_request(
                    (f64::from(self.size.0) * zoom).round().max(1.0) as i32,
                    (f64::from(self.size.1) * zoom).round().max(1.0) as i32,
                );
                self.widget
                    .set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Automatic);
            }
        }
    }
}
