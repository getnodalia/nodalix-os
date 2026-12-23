//! A picture that can be changed: the viewer with a toolbar over it to turn, flip, crop, adjust,
//! resize and draw on the picture, with every step undoable, and saving it.
//!
//! The picture being edited is a `Raster` (plain pixels, in `vista-core`); each change makes the
//! next one in a short history, so undo is a step back. Drawing happens on the pixels with
//! cairo, so what is saved is what is on the screen.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;

use ndl::gtk::{self, cairo, gdk, gdk_pixbuf, glib, prelude::*};
use nodalia_gtk as ndl;
use vista_core::raster::{arrow_barbs, crop_area, Adjust, Flip, Raster, Turn};

use crate::fsutil::{finish, temp_for};
use crate::i18n::tr;
use crate::image::ImageView;

/// Snapshots of the picture kept for undo, as a whole: more than this and the oldest go.
const HISTORY_BYTES: usize = 600 * 1024 * 1024;
/// A crop smaller than this many pixels either way is not one.
const MIN_CROP: usize = 8;
/// Pictures are previewed (while a slider moves) at no more than this many pixels.
const PREVIEW_PIXELS: usize = 1_500_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Move,
    Crop,
    Pen,
    Arrow,
    Rectangle,
    Ellipse,
    Text,
}

/// Two opposite corners of a rectangle, in picture pixels.
type Corners = ((f64, f64), (f64, f64));

/// One drawn mark, in picture pixels.
#[derive(Clone, Debug)]
enum Shape {
    Pen(Vec<(f64, f64)>),
    Arrow((f64, f64), (f64, f64)),
    Rectangle((f64, f64), (f64, f64)),
    Ellipse((f64, f64), (f64, f64)),
    Text((f64, f64), String),
}

struct History {
    steps: Vec<Raster>,
    at: usize,
    /// The step that is on disk, or none when it is gone from the history.
    saved: Option<usize>,
}

impl History {
    fn current(&self) -> &Raster {
        &self.steps[self.at]
    }

    fn push(&mut self, next: Raster) {
        self.steps.truncate(self.at + 1);
        if self.saved.is_some_and(|s| s > self.at) {
            self.saved = None;
        }
        self.steps.push(next);
        self.at = self.steps.len() - 1;
        // The oldest steps go once the history is too big, but never the last two.
        while self.steps.len() > 2
            && self.steps.iter().map(Raster::bytes).sum::<usize>() > HISTORY_BYTES
        {
            self.steps.remove(0);
            self.at -= 1;
            self.saved = self.saved.and_then(|s| s.checked_sub(1));
        }
    }
}

pub struct Photo {
    pub widget: gtk::Box,
    view: Rc<ImageView>,
    bar: gtk::Revealer,
    layer: gtk::DrawingArea,
    history: RefCell<Option<History>>,
    tool: Cell<Tool>,
    tools: RefCell<Vec<(Tool, gtk::ToggleButton)>>,
    colour: gtk::ColorDialogButton,
    /// The drag in progress, in picture pixels.
    drag: RefCell<Vec<(f64, f64)>>,
    /// The crop drawn and not yet applied.
    crop: Cell<Option<Corners>>,
    apply_crop: gtk::Button,
    undo_button: gtk::Button,
    redo_button: gtk::Button,
    popover: RefCell<Option<gtk::Popover>>,
    changed: RefCell<Option<Rc<dyn Fn()>>>,
}

impl Photo {
    pub fn new(texture: &gdk::Texture) -> Rc<Self> {
        let colour = gtk::ColorDialogButton::new(Some(gtk::ColorDialog::new()));
        colour.set_rgba(&gdk::RGBA::new(0.9, 0.12, 0.1, 1.0));
        colour.set_tooltip_text(Some(tr("Colour")));
        let this = Rc::new(Self {
            widget: gtk::Box::new(gtk::Orientation::Vertical, 0),
            view: ImageView::new(texture),
            bar: gtk::Revealer::new(),
            layer: gtk::DrawingArea::new(),
            history: RefCell::new(None),
            tool: Cell::new(Tool::Move),
            tools: RefCell::new(Vec::new()),
            colour,
            drag: RefCell::new(Vec::new()),
            crop: Cell::new(None),
            apply_crop: gtk::Button::with_label(tr("Apply crop")),
            undo_button: gtk::Button::from_icon_name("edit-undo-symbolic"),
            redo_button: gtk::Button::from_icon_name("edit-redo-symbolic"),
            popover: RefCell::new(None),
            changed: RefCell::new(None),
        });
        this.build();
        this
    }

    // ----- showing ------------------------------------------------------------------------

    pub fn zoom_in(&self) {
        self.view.zoom_in();
    }

    pub fn zoom_out(&self) {
        self.view.zoom_out();
    }

    pub fn fit(&self) {
        self.view.fit();
    }

    pub fn actual_size(&self) {
        self.view.actual_size();
    }

    /// The picture's size in pixels.
    pub fn size(&self) -> (i32, i32) {
        self.view.size()
    }

    /// The picture as it is on screen, with what was drawn on it.
    pub fn picture(&self) -> Option<gdk::Texture> {
        self.view.paintable().and_downcast::<gdk::Texture>()
    }

    /// Calls `run` whenever the picture or what can be done to it changes.
    pub fn connect_changed(&self, run: impl Fn() + 'static) {
        *self.changed.borrow_mut() = Some(Rc::new(run));
    }

    fn notify(&self) {
        self.sync_buttons();
        let run = self.changed.borrow().clone();
        if let Some(run) = run {
            run();
        }
    }

    // ----- the history --------------------------------------------------------------------

    /// Reads the pixels from the picture the first time it is to be changed.
    fn begin(&self) -> bool {
        if self.history.borrow().is_some() {
            return true;
        }
        let Some(paintable) = self.view.paintable() else {
            return false;
        };
        let Some(raster) = raster_of(&paintable) else {
            return false;
        };
        *self.history.borrow_mut() = Some(History {
            steps: vec![raster],
            at: 0,
            saved: Some(0),
        });
        true
    }

    pub fn is_modified(&self) -> bool {
        self.history
            .borrow()
            .as_ref()
            .is_some_and(|h| h.saved != Some(h.at))
    }

    pub fn can_undo(&self) -> bool {
        self.history.borrow().as_ref().is_some_and(|h| h.at > 0)
    }

    pub fn can_redo(&self) -> bool {
        self.history
            .borrow()
            .as_ref()
            .is_some_and(|h| h.at + 1 < h.steps.len())
    }

    pub fn forget_changes(&self) {
        if let Some(h) = self.history.borrow_mut().as_mut() {
            h.saved = Some(h.at);
        }
        self.notify();
    }

    /// Makes the next step of the history from the current picture and shows it.
    fn change(&self, make: impl FnOnce(&Raster) -> Option<Raster>) {
        if !self.begin() {
            return;
        }
        let next = {
            let history = self.history.borrow();
            history.as_ref().and_then(|h| make(h.current()))
        };
        if let Some(next) = next {
            if let Some(h) = self.history.borrow_mut().as_mut() {
                h.push(next);
            }
            self.show_current();
            self.notify();
        }
    }

    fn show_current(&self) {
        let texture = self
            .history
            .borrow()
            .as_ref()
            .map(|h| texture_of(h.current()));
        if let Some(texture) = texture {
            self.view.set_texture(&texture);
        }
        self.crop.set(None);
        self.layer.queue_draw();
    }

    pub fn undo(&self) {
        let moved = self.history.borrow_mut().as_mut().is_some_and(|h| {
            let can = h.at > 0;
            if can {
                h.at -= 1;
            }
            can
        });
        if moved {
            self.show_current();
            self.notify();
        }
    }

    pub fn redo(&self) {
        let moved = self.history.borrow_mut().as_mut().is_some_and(|h| {
            let can = h.at + 1 < h.steps.len();
            if can {
                h.at += 1;
            }
            can
        });
        if moved {
            self.show_current();
            self.notify();
        }
    }

    // ----- the toolbar --------------------------------------------------------------------

    /// Shows or hides the toolbar.
    pub fn set_editing(&self, on: bool) {
        self.bar.set_reveal_child(on);
        if !on {
            self.pick(Tool::Move);
        }
    }

    fn build(self: &Rc<Self>) {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        row.set_margin_start(8);
        row.set_margin_end(8);
        row.set_margin_top(6);
        row.set_margin_bottom(6);

        let turns = linked();
        for (icon, tip, run) in [
            (
                "object-rotate-left-symbolic",
                "Rotate left",
                Op::Turn(Turn::Left),
            ),
            (
                "object-rotate-right-symbolic",
                "Rotate right",
                Op::Turn(Turn::Right),
            ),
            (
                "object-flip-horizontal-symbolic",
                "Flip horizontally",
                Op::Flip(Flip::Horizontal),
            ),
            (
                "object-flip-vertical-symbolic",
                "Flip vertically",
                Op::Flip(Flip::Vertical),
            ),
        ] {
            let button = gtk::Button::from_icon_name(icon);
            button.set_tooltip_text(Some(tr(tip)));
            let weak = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.change(|r| {
                        Some(match run {
                            Op::Turn(t) => r.turned(t),
                            Op::Flip(f) => r.flipped(f),
                        })
                    });
                }
            });
            turns.append(&button);
        }
        row.append(&turns);

        let shape = linked();
        for (tool, label) in [
            (Tool::Crop, "Crop"),
            (Tool::Pen, "Pen"),
            (Tool::Arrow, "Arrow"),
            (Tool::Rectangle, "Box"),
            (Tool::Ellipse, "Oval"),
            (Tool::Text, "Text"),
        ] {
            let button = gtk::ToggleButton::with_label(tr(label));
            let weak = Rc::downgrade(self);
            button.connect_toggled(move |b| {
                if let Some(this) = weak.upgrade() {
                    if b.is_active() {
                        this.pick(tool);
                    } else if this.tool.get() == tool {
                        this.pick(Tool::Move);
                    }
                }
            });
            shape.append(&button);
            self.tools.borrow_mut().push((tool, button));
        }
        row.append(&shape);
        row.append(&self.colour);

        self.apply_crop.add_css_class("suggested-action");
        self.apply_crop.set_visible(false);
        let weak = Rc::downgrade(self);
        self.apply_crop.connect_clicked(move |_| {
            if let Some(this) = weak.upgrade() {
                this.commit_crop();
            }
        });
        row.append(&self.apply_crop);

        let adjust = gtk::MenuButton::new();
        adjust.set_label(tr("Adjust"));
        adjust.set_popover(Some(&self.adjust_popover()));
        let resize = gtk::MenuButton::new();
        resize.set_label(tr("Resize"));
        resize.set_popover(Some(&self.resize_popover()));
        let numbers = linked();
        numbers.append(&adjust);
        numbers.append(&resize);
        row.append(&numbers);

        let history = linked();
        self.undo_button.set_tooltip_text(Some(tr("Undo")));
        self.redo_button.set_tooltip_text(Some(tr("Redo")));
        for (button, redo) in [(&self.undo_button, false), (&self.redo_button, true)] {
            let weak = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(this) = weak.upgrade() {
                    if redo {
                        this.redo();
                    } else {
                        this.undo();
                    }
                }
            });
            history.append(button);
        }
        row.append(&history);

        // On a narrow window the toolbar scrolls sideways rather than making the window wide.
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_child(Some(&row));
        scroller.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Never);
        scroller.add_css_class("vista-photo-bar");
        self.bar.set_child(Some(&scroller));
        self.bar
            .set_transition_type(gtk::RevealerTransitionType::SlideDown);

        // The layer over the picture takes the pointer only while a tool is in use.
        self.layer.set_hexpand(true);
        self.layer.set_vexpand(true);
        self.layer.set_can_target(false);
        let weak = Rc::downgrade(self);
        self.layer.set_draw_func(move |_, cr, _, _| {
            if let Some(this) = weak.upgrade() {
                this.paint_layer(cr);
            }
        });
        let weak = Rc::downgrade(self);
        self.view.connect_moved(move || {
            if let Some(this) = weak.upgrade() {
                this.layer.queue_draw();
            }
        });
        self.gestures();

        let stage = gtk::Overlay::new();
        stage.set_child(Some(&self.view.widget));
        stage.add_overlay(&self.layer);
        stage.set_hexpand(true);
        stage.set_vexpand(true);
        self.widget.append(&self.bar);
        self.widget.append(&stage);
        self.widget.set_hexpand(true);
        self.widget.set_vexpand(true);
        self.sync_buttons();
    }

    fn sync_buttons(&self) {
        self.undo_button.set_sensitive(self.can_undo());
        self.redo_button.set_sensitive(self.can_redo());
    }

    fn pick(&self, tool: Tool) {
        self.dismiss_popover();
        self.tool.set(tool);
        self.crop.set(None);
        self.apply_crop.set_visible(false);
        for (t, button) in self.tools.borrow().iter() {
            if button.is_active() != (*t == tool) {
                button.set_active(*t == tool);
            }
        }
        self.layer.set_can_target(tool != Tool::Move);
        self.layer.set_cursor_from_name(Some(if tool == Tool::Text {
            "text"
        } else {
            "crosshair"
        }));
        self.layer.queue_draw();
    }

    fn adjust_popover(self: &Rc<Self>) -> gtk::Popover {
        let popover = gtk::Popover::new();
        let column = gtk::Box::new(gtk::Orientation::Vertical, 8);
        column.set_margin_start(10);
        column.set_margin_end(10);
        column.set_margin_top(10);
        column.set_margin_bottom(10);
        let scales: Vec<gtk::Scale> = ["Brightness", "Contrast", "Saturation"]
            .iter()
            .map(|label| {
                column.append(&gtk::Label::builder().label(tr(label)).xalign(0.0).build());
                let scale =
                    gtk::Scale::with_range(gtk::Orientation::Horizontal, -100.0, 100.0, 1.0);
                scale.set_width_request(240);
                scale.set_value(0.0);
                column.append(&scale);
                scale
            })
            .collect();
        let read = {
            let scales = scales.clone();
            move || Adjust {
                brightness: scales[0].value() / 100.0,
                contrast: scales[1].value() / 100.0,
                saturation: scales[2].value() / 100.0,
            }
        };
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        buttons.set_halign(gtk::Align::End);
        let reset = gtk::Button::with_label(tr("Reset"));
        let apply = gtk::Button::with_label(tr("Apply"));
        apply.add_css_class("suggested-action");
        buttons.append(&reset);
        buttons.append(&apply);
        column.append(&buttons);
        popover.set_child(Some(&column));

        // While a slider moves the picture shown is a smaller copy, changed; the real one is
        // changed when the change is applied.
        for scale in &scales {
            let (weak, read) = (Rc::downgrade(self), read.clone());
            scale.connect_value_changed(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.preview(&read());
                }
            });
        }
        {
            let scales = scales.clone();
            reset.connect_clicked(move |_| {
                for s in &scales {
                    s.set_value(0.0);
                }
            });
        }
        {
            let (weak, popover, scales) = (Rc::downgrade(self), popover.clone(), scales.clone());
            apply.connect_clicked(move |_| {
                if let Some(this) = weak.upgrade() {
                    let by = read();
                    this.change(|r| Some(r.adjusted(&by)));
                }
                for s in &scales {
                    s.set_value(0.0);
                }
                popover.popdown();
            });
        }
        {
            let weak = Rc::downgrade(self);
            popover.connect_closed(move |_| {
                if let Some(this) = weak.upgrade() {
                    // Closed without applying: back to the picture as it is.
                    this.show_current();
                }
            });
        }
        popover
    }

    fn preview(&self, by: &Adjust) {
        if !self.begin() {
            return;
        }
        let texture = self.history.borrow().as_ref().map(|h| {
            let r = h.current();
            let small = shrunk(r);
            texture_of(&small.adjusted(by))
        });
        if let Some(texture) = texture {
            // The preview is smaller, so it is shown at the picture's own size.
            self.view.show_preview(&texture);
        }
    }

    fn resize_popover(self: &Rc<Self>) -> gtk::Popover {
        let popover = gtk::Popover::new();
        let grid = gtk::Grid::new();
        grid.set_row_spacing(8);
        grid.set_column_spacing(8);
        grid.set_margin_start(10);
        grid.set_margin_end(10);
        grid.set_margin_top(10);
        grid.set_margin_bottom(10);
        let width = gtk::SpinButton::with_range(1.0, 20000.0, 1.0);
        let height = gtk::SpinButton::with_range(1.0, 20000.0, 1.0);
        grid.attach(&gtk::Label::new(Some(tr("Width"))), 0, 0, 1, 1);
        grid.attach(&width, 1, 0, 1, 1);
        grid.attach(&gtk::Label::new(Some(tr("Height"))), 0, 1, 1, 1);
        grid.attach(&height, 1, 1, 1, 1);
        let keep = gtk::CheckButton::with_label(tr("Keep the proportions"));
        keep.set_active(true);
        grid.attach(&keep, 0, 2, 2, 1);
        let apply = gtk::Button::with_label(tr("Apply"));
        apply.add_css_class("suggested-action");
        apply.set_halign(gtk::Align::End);
        grid.attach(&apply, 0, 3, 2, 1);
        popover.set_child(Some(&grid));

        // Filled from the picture each time the popover opens; changing one number moves the
        // other when the proportions are kept.
        let busy = Rc::new(Cell::new(false));
        {
            let (weak, width, height) = (Rc::downgrade(self), width.clone(), height.clone());
            let busy = busy.clone();
            popover.connect_show(move |_| {
                if let Some(this) = weak.upgrade() {
                    let (w, h) = this.size();
                    busy.set(true);
                    width.set_value(f64::from(w));
                    height.set_value(f64::from(h));
                    busy.set(false);
                }
            });
        }
        for (from, to, wide) in [(&width, &height, true), (&height, &width, false)] {
            let (weak, to, keep, busy) =
                (Rc::downgrade(self), to.clone(), keep.clone(), busy.clone());
            from.connect_value_changed(move |from| {
                let Some(this) = weak.upgrade() else { return };
                if busy.get() || !keep.is_active() {
                    return;
                }
                let (w, h) = this.size();
                let ratio = f64::from(w) / f64::from(h);
                busy.set(true);
                to.set_value(if wide {
                    (from.value() / ratio).round().max(1.0)
                } else {
                    (from.value() * ratio).round().max(1.0)
                });
                busy.set(false);
            });
        }
        {
            let (weak, popover) = (Rc::downgrade(self), popover.clone());
            apply.connect_clicked(move |_| {
                if let Some(this) = weak.upgrade() {
                    let (w, h) = (width.value_as_int(), height.value_as_int());
                    this.change(|r| resized(r, w, h));
                }
                popover.popdown();
            });
        }
        popover
    }

    // ----- the pointer --------------------------------------------------------------------

    /// A point of the view as a point of the picture.
    fn to_picture(&self, x: f64, y: f64) -> (f64, f64) {
        let (scale, ox, oy) = self.view.geometry();
        ((x - ox) / scale, (y - oy) / scale)
    }

    fn gestures(self: &Rc<Self>) {
        let drag = gtk::GestureDrag::new();
        drag.set_button(gdk::BUTTON_PRIMARY);
        let weak = Rc::downgrade(self);
        drag.connect_drag_begin({
            let weak = weak.clone();
            move |_, x, y| {
                if let Some(this) = weak.upgrade() {
                    this.dismiss_popover();
                    let at = this.to_picture(x, y);
                    *this.drag.borrow_mut() = vec![at];
                    this.layer.queue_draw();
                }
            }
        });
        drag.connect_drag_update({
            let weak = weak.clone();
            move |gesture, dx, dy| {
                let (Some(this), Some((x, y))) = (weak.upgrade(), gesture.start_point()) else {
                    return;
                };
                let at = this.to_picture(x + dx, y + dy);
                let mut points = this.drag.borrow_mut();
                if this.tool.get() == Tool::Pen {
                    points.push(at);
                } else {
                    points.truncate(1);
                    points.push(at);
                }
                drop(points);
                this.layer.queue_draw();
            }
        });
        drag.connect_drag_end({
            let weak = weak.clone();
            move |gesture, dx, dy| {
                let (Some(this), Some((x, y))) = (weak.upgrade(), gesture.start_point()) else {
                    return;
                };
                let end = this.to_picture(x + dx, y + dy);
                this.finish_drag(end, (x + dx, y + dy));
            }
        });
        self.layer.add_controller(drag);
    }

    fn finish_drag(self: &Rc<Self>, end: (f64, f64), at: (f64, f64)) {
        let points = std::mem::take(&mut *self.drag.borrow_mut());
        let Some(start) = points.first().copied() else {
            return;
        };
        let moved = (end.0 - start.0).hypot(end.1 - start.1);
        let shape = match self.tool.get() {
            Tool::Crop => {
                if moved > 2.0 {
                    self.crop.set(Some((start, end)));
                    self.apply_crop.set_visible(self.crop_rect().is_some());
                }
                None
            }
            Tool::Pen if points.len() > 1 => Some(Shape::Pen(points)),
            Tool::Arrow if moved > 2.0 => Some(Shape::Arrow(start, end)),
            Tool::Rectangle if moved > 2.0 => Some(Shape::Rectangle(start, end)),
            Tool::Ellipse if moved > 2.0 => Some(Shape::Ellipse(start, end)),
            Tool::Text if moved <= 2.0 => {
                self.ask_text(start, at);
                None
            }
            _ => None,
        };
        if let Some(shape) = shape {
            self.commit(&shape);
        }
        self.layer.queue_draw();
    }

    fn crop_rect(&self) -> Option<(usize, usize, usize, usize)> {
        let (a, b) = self.crop.get()?;
        let (w, h) = self.view.size();
        crop_area(a, b, (w.max(1) as usize, h.max(1) as usize), MIN_CROP)
    }

    fn commit_crop(&self) {
        if let Some((x, y, w, h)) = self.crop_rect() {
            self.change(|r| r.cropped(x, y, w, h));
        }
        self.pick(Tool::Move);
    }

    fn commit(&self, shape: &Shape) {
        let colour = self.colour.rgba();
        self.change(|r| draw(r, shape, &colour));
    }

    fn ask_text(self: &Rc<Self>, at: (f64, f64), view_point: (f64, f64)) {
        self.dismiss_popover();
        let popover = gtk::Popover::new();
        popover.set_parent(&self.layer);
        popover.set_autohide(true);
        popover.set_pointing_to(Some(&gdk::Rectangle::new(
            view_point.0 as i32,
            view_point.1 as i32,
            1,
            1,
        )));
        let entry = gtk::Entry::new();
        entry.set_placeholder_text(Some(tr("Text")));
        entry.set_width_chars(24);
        popover.set_child(Some(&entry));
        let weak = Rc::downgrade(self);
        entry.connect_activate(move |entry| {
            if let Some(this) = weak.upgrade() {
                let text = entry.text().trim().to_string();
                if !text.is_empty() {
                    this.commit(&Shape::Text(at, text));
                }
                this.dismiss_popover();
            }
        });
        popover.popup();
        entry.grab_focus();
        *self.popover.borrow_mut() = Some(popover);
    }

    fn dismiss_popover(&self) {
        if let Some(popover) = self.popover.borrow_mut().take() {
            popover.popdown();
            popover.unparent();
        }
    }

    /// True while a word is being typed on the picture.
    pub fn is_typing(&self) -> bool {
        self.popover.borrow().is_some()
    }

    // ----- drawing over the picture -------------------------------------------------------

    fn paint_layer(&self, cr: &cairo::Context) {
        let (scale, ox, oy) = self.view.geometry();
        let (iw, ih) = self.view.size();
        if let Some((a, b)) = self.crop.get() {
            // The picture dimmed outside the crop.
            let (x1, x2) = (
                a.0.min(b.0).clamp(0.0, f64::from(iw)),
                a.0.max(b.0).clamp(0.0, f64::from(iw)),
            );
            let (y1, y2) = (
                a.1.min(b.1).clamp(0.0, f64::from(ih)),
                a.1.max(b.1).clamp(0.0, f64::from(ih)),
            );
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.5);
            cr.rectangle(ox, oy, f64::from(iw) * scale, f64::from(ih) * scale);
            cr.rectangle(
                ox + x1 * scale,
                oy + y1 * scale,
                (x2 - x1) * scale,
                (y2 - y1) * scale,
            );
            cr.set_fill_rule(cairo::FillRule::EvenOdd);
            let _ = cr.fill();
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.95);
            cr.set_line_width(1.5);
            cr.rectangle(
                ox + x1 * scale,
                oy + y1 * scale,
                (x2 - x1) * scale,
                (y2 - y1) * scale,
            );
            let _ = cr.stroke();
        }
        let points = self.drag.borrow().clone();
        if let (Some(&start), Some(&end)) = (points.first(), points.last()) {
            let shape = match self.tool.get() {
                Tool::Crop => {
                    cr.set_source_rgba(1.0, 1.0, 1.0, 0.9);
                    cr.set_line_width(1.5);
                    cr.rectangle(
                        ox + start.0.min(end.0) * scale,
                        oy + start.1.min(end.1) * scale,
                        (end.0 - start.0).abs() * scale,
                        (end.1 - start.1).abs() * scale,
                    );
                    let _ = cr.stroke();
                    return;
                }
                Tool::Pen => Shape::Pen(points),
                Tool::Arrow => Shape::Arrow(start, end),
                Tool::Rectangle => Shape::Rectangle(start, end),
                Tool::Ellipse => Shape::Ellipse(start, end),
                _ => return,
            };
            cr.translate(ox, oy);
            cr.scale(scale, scale);
            paint_shape(
                cr,
                &shape,
                &self.colour.rgba(),
                stroke_for(iw as usize, ih as usize),
            );
        }
    }

    // ----- saving -------------------------------------------------------------------------

    /// Whether a file called this can be written with the picture's pixels.
    pub fn can_write(path: &Path) -> bool {
        format_of(path).is_some()
    }

    /// Writes the picture, as it is now, to `dest` in the format its name asks for.
    pub fn save_to(&self, dest: &Path) -> Result<(), String> {
        let Some(format) = format_of(dest) else {
            return Err(tr("This kind of picture can't be written.").to_string());
        };
        let raster = {
            let history = self.history.borrow();
            match history.as_ref() {
                Some(h) => h.current().clone(),
                None => {
                    let paintable = self
                        .view
                        .paintable()
                        .ok_or_else(|| tr("Nothing to save.").to_string())?;
                    raster_of(&paintable).ok_or_else(|| tr("Nothing to save.").to_string())?
                }
            }
        };
        let pixbuf = pixbuf_of(&raster).ok_or_else(|| tr("Nothing to save.").to_string())?;
        let temp = temp_for(dest);
        let options: &[(&str, &str)] = if format == "jpeg" {
            &[("quality", "92")]
        } else {
            &[]
        };
        if let Err(e) = pixbuf.savev(&temp, format, options) {
            let _ = std::fs::remove_file(&temp);
            return Err(e.message().to_string());
        }
        finish(&temp, dest)?;
        if let Some(h) = self.history.borrow_mut().as_mut() {
            h.saved = Some(h.at);
        }
        self.notify();
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum Op {
    Turn(Turn),
    Flip(Flip),
}

fn linked() -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    b.add_css_class("linked");
    b
}

/// The format a file name asks for, among the ones that can be written.
pub fn format_of(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("png"),
        "jpg" | "jpeg" => Some("jpeg"),
        "webp" => Some("webp"),
        "tif" | "tiff" => Some("tiff"),
        "bmp" => Some("bmp"),
        _ => None,
    }
}

// ----- pixels, textures and drawing ---------------------------------------------------------

fn raster_of(paintable: &gdk::Paintable) -> Option<Raster> {
    let texture = paintable.downcast_ref::<gdk::Texture>()?;
    let mut downloader = gdk::TextureDownloader::new(texture);
    downloader.set_format(gdk::MemoryFormat::R8g8b8a8);
    let (bytes, stride) = downloader.download_bytes();
    let (w, h) = (texture.width() as usize, texture.height() as usize);
    let mut rgba = Vec::with_capacity(w * h * 4);
    for row in 0..h {
        rgba.extend_from_slice(bytes.get(row * stride..row * stride + w * 4)?);
    }
    Raster::new(w, h, rgba)
}

fn texture_of(raster: &Raster) -> gdk::Texture {
    let bytes = glib::Bytes::from(raster.rgba());
    gdk::MemoryTexture::new(
        raster.width() as i32,
        raster.height() as i32,
        gdk::MemoryFormat::R8g8b8a8,
        &bytes,
        raster.width() * 4,
    )
    .upcast()
}

fn pixbuf_of(raster: &Raster) -> Option<gdk_pixbuf::Pixbuf> {
    let bytes = glib::Bytes::from(raster.rgba());
    Some(gdk_pixbuf::Pixbuf::from_bytes(
        &bytes,
        gdk_pixbuf::Colorspace::Rgb,
        true,
        8,
        i32::try_from(raster.width()).ok()?,
        i32::try_from(raster.height()).ok()?,
        i32::try_from(raster.width() * 4).ok()?,
    ))
}

/// A copy small enough to adjust while a slider moves.
fn shrunk(r: &Raster) -> Raster {
    let pixels = r.width() * r.height();
    if pixels <= PREVIEW_PIXELS {
        return r.clone();
    }
    let factor = (pixels as f64 / PREVIEW_PIXELS as f64).sqrt();
    let (w, h) = (
        ((r.width() as f64 / factor) as usize).max(1),
        ((r.height() as f64 / factor) as usize).max(1),
    );
    resized(r, w as i32, h as i32).unwrap_or_else(|| r.clone())
}

fn resized(r: &Raster, width: i32, height: i32) -> Option<Raster> {
    if width < 1 || height < 1 {
        return None;
    }
    let pixbuf = pixbuf_of(r)?;
    let scaled = pixbuf.scale_simple(width, height, gdk_pixbuf::InterpType::Bilinear)?;
    let (w, h) = (scaled.width() as usize, scaled.height() as usize);
    let stride = scaled.rowstride() as usize;
    let channels = scaled.n_channels() as usize;
    let data = scaled.read_pixel_bytes();
    let mut rgba = Vec::with_capacity(w * h * 4);
    for row in 0..h {
        for col in 0..w {
            let at = row * stride + col * channels;
            let px = data.get(at..at + channels)?;
            rgba.extend_from_slice(&[px[0], px[1], px[2], if channels == 4 { px[3] } else { 255 }]);
        }
    }
    Raster::new(w, h, rgba)
}

/// The thickness of a stroke for a picture of this size, so that it shows on a photo and on an icon.
fn stroke_for(width: usize, height: usize) -> f64 {
    (width.max(height) as f64 / 220.0).max(2.0)
}

fn draw(r: &Raster, shape: &Shape, colour: &gdk::RGBA) -> Option<Raster> {
    let (w, h) = (
        i32::try_from(r.width()).ok()?,
        i32::try_from(r.height()).ok()?,
    );
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).ok()?;
    {
        // The pixels go in multiplied by their alpha, as cairo keeps them.
        let stride = surface.stride() as usize;
        let mut data = surface.data().ok()?;
        for (y, row) in r.rgba().chunks_exact(r.width() * 4).enumerate() {
            for (x, px) in row.chunks_exact(4).enumerate() {
                let a = u32::from(px[3]);
                let m = |c: u8| ((u32::from(c) * a + 127) / 255) as u8;
                let at = y * stride + x * 4;
                data[at..at + 4].copy_from_slice(&[m(px[2]), m(px[1]), m(px[0]), px[3]]);
            }
        }
    }
    {
        let cr = cairo::Context::new(&surface).ok()?;
        paint_shape(&cr, shape, colour, stroke_for(r.width(), r.height()));
    }
    surface.flush();
    let stride = surface.stride() as usize;
    let data = surface.data().ok()?;
    let mut rgba = Vec::with_capacity(r.rgba().len());
    for y in 0..r.height() {
        for x in 0..r.width() {
            let at = y * stride + x * 4;
            let (b, g, rr, a) = (data[at], data[at + 1], data[at + 2], data[at + 3]);
            let un = |c: u8| {
                if a == 0 {
                    0
                } else {
                    ((u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8
                }
            };
            rgba.extend_from_slice(&[un(rr), un(g), un(b), a]);
        }
    }
    Raster::new(r.width(), r.height(), rgba)
}

/// Draws one mark with `cr`, whose units are picture pixels.
fn paint_shape(cr: &cairo::Context, shape: &Shape, colour: &gdk::RGBA, width: f64) {
    cr.set_source_rgba(
        f64::from(colour.red()),
        f64::from(colour.green()),
        f64::from(colour.blue()),
        f64::from(colour.alpha()),
    );
    cr.set_line_width(width);
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);
    match shape {
        Shape::Pen(points) => {
            if let Some((first, rest)) = points.split_first() {
                cr.move_to(first.0, first.1);
                for p in rest {
                    cr.line_to(p.0, p.1);
                }
                let _ = cr.stroke();
            }
        }
        Shape::Arrow(from, to) => {
            cr.move_to(from.0, from.1);
            cr.line_to(to.0, to.1);
            let _ = cr.stroke();
            if let Some([a, b]) = arrow_barbs(*from, *to, width * 5.0) {
                cr.move_to(a.0, a.1);
                cr.line_to(to.0, to.1);
                cr.line_to(b.0, b.1);
                let _ = cr.stroke();
            }
        }
        Shape::Rectangle(a, b) => {
            cr.rectangle(
                a.0.min(b.0),
                a.1.min(b.1),
                (b.0 - a.0).abs(),
                (b.1 - a.1).abs(),
            );
            let _ = cr.stroke();
        }
        Shape::Ellipse(a, b) => {
            let (rx, ry) = ((b.0 - a.0).abs() / 2.0, (b.1 - a.1).abs() / 2.0);
            if rx > 0.0 && ry > 0.0 {
                let _ = cr.save();
                cr.translate((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
                cr.scale(rx, ry);
                cr.arc(0.0, 0.0, 1.0, 0.0, std::f64::consts::TAU);
                let _ = cr.restore();
                let _ = cr.stroke();
            }
        }
        Shape::Text(at, text) => {
            // Large enough to read on the picture: a thirtieth of its longer side, at least 14.
            let size = (width * 220.0 / 30.0).max(14.0);
            cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
            cr.set_font_size(size);
            cr.move_to(at.0, at.1 + size);
            let _ = cr.show_text(text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(w: usize, h: usize, px: [u8; 4]) -> Raster {
        Raster::new(w, h, px.repeat(w * h)).expect("a picture")
    }

    fn at(r: &Raster, x: usize, y: usize) -> [u8; 4] {
        let i = (y * r.width() + x) * 4;
        [
            r.rgba()[i],
            r.rgba()[i + 1],
            r.rgba()[i + 2],
            r.rgba()[i + 3],
        ]
    }

    #[test]
    fn the_formats_that_can_be_written() {
        for (name, want) in [
            ("a.png", Some("png")),
            ("a.JPG", Some("jpeg")),
            ("a.jpeg", Some("jpeg")),
            ("a.webp", Some("webp")),
            ("a.tif", Some("tiff")),
            ("a.bmp", Some("bmp")),
            ("a.svg", None),
            ("a.heic", None),
            ("a", None),
        ] {
            assert_eq!(format_of(Path::new(name)), want, "{name}");
        }
    }

    #[test]
    fn a_new_step_cuts_off_what_was_undone() {
        let mut h = History {
            steps: vec![flat(1, 1, [0, 0, 0, 255])],
            at: 0,
            saved: Some(0),
        };
        h.push(flat(1, 1, [1, 0, 0, 255]));
        h.push(flat(1, 1, [2, 0, 0, 255]));
        assert_eq!((h.steps.len(), h.at), (3, 2));
        h.at = 0;
        h.push(flat(1, 1, [9, 0, 0, 255]));
        assert_eq!((h.steps.len(), h.at), (2, 1));
        assert_eq!(h.current().rgba()[0], 9);
    }

    #[test]
    fn the_saved_step_is_forgotten_when_it_is_cut_off() {
        let mut h = History {
            steps: vec![flat(1, 1, [0, 0, 0, 255])],
            at: 0,
            saved: Some(0),
        };
        h.push(flat(1, 1, [1, 0, 0, 255]));
        h.saved = Some(1);
        h.at = 0;
        h.push(flat(1, 1, [2, 0, 0, 255]));
        assert_eq!(h.saved, None);
    }

    #[test]
    fn a_rectangle_is_drawn_on_the_pixels_and_the_rest_is_left() {
        let white = flat(100, 100, [255, 255, 255, 255]);
        let red = gdk::RGBA::new(1.0, 0.0, 0.0, 1.0);
        let out = draw(&white, &Shape::Rectangle((20.0, 20.0), (80.0, 80.0)), &red).expect("drawn");
        // On the outline: red. Inside and outside it: as before.
        assert_eq!(at(&out, 20, 50), [255, 0, 0, 255]);
        assert_eq!(at(&out, 50, 50), [255, 255, 255, 255]);
        assert_eq!(at(&out, 5, 5), [255, 255, 255, 255]);
        assert_eq!((out.width(), out.height()), (100, 100));
    }

    #[test]
    fn drawing_keeps_transparent_pixels_transparent() {
        let clear = flat(50, 50, [0, 0, 0, 0]);
        let red = gdk::RGBA::new(1.0, 0.0, 0.0, 1.0);
        let out = draw(&clear, &Shape::Arrow((5.0, 5.0), (30.0, 30.0)), &red).expect("drawn");
        assert_eq!(at(&out, 45, 5), [0, 0, 0, 0]);
        // On the line, the colour comes out as it was chosen, not darkened by the alpha.
        assert_eq!(at(&out, 17, 17)[3], 255);
        assert_eq!(&at(&out, 17, 17)[..3], &[255, 0, 0]);
    }

    #[test]
    fn a_pen_stroke_and_text_leave_marks() {
        let white = flat(200, 200, [255, 255, 255, 255]);
        let black = gdk::RGBA::new(0.0, 0.0, 0.0, 1.0);
        let pen = draw(
            &white,
            &Shape::Pen(vec![(10.0, 10.0), (100.0, 100.0)]),
            &black,
        )
        .expect("drawn");
        assert_ne!(pen, white);
        let text =
            draw(&white, &Shape::Text((10.0, 10.0), "Hi".to_string()), &black).expect("drawn");
        assert_ne!(text, white);
    }

    #[test]
    fn resizing_gives_the_size_asked_for() {
        let r = flat(40, 20, [10, 20, 30, 255]);
        let small = resized(&r, 20, 10).expect("resized");
        assert_eq!((small.width(), small.height()), (20, 10));
        assert_eq!(at(&small, 3, 3), [10, 20, 30, 255]);
        assert!(resized(&r, 0, 10).is_none());
    }

    #[test]
    fn a_picture_survives_being_saved_as_a_png() {
        let mut rgba = vec![0u8; 8 * 4 * 4];
        for px in rgba.chunks_exact_mut(4) {
            px.copy_from_slice(&[200, 100, 50, 255]);
        }
        let r = Raster::new(8, 4, rgba).expect("a picture");
        let dir = std::env::temp_dir().join(format!("vista-photo-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let file = dir.join("out.png");
        pixbuf_of(&r)
            .expect("a pixbuf")
            .savev(&file, "png", &[])
            .expect("written");
        let back = gdk_pixbuf::Pixbuf::from_file(&file).expect("read back");
        assert_eq!((back.width(), back.height()), (8, 4));
        assert_eq!(&back.read_pixel_bytes()[..3], &[200, 100, 50]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn strokes_grow_with_the_picture_but_never_vanish() {
        assert_eq!(stroke_for(100, 100), 2.0);
        assert!(stroke_for(4400, 3000) > stroke_for(1100, 800));
    }
}
