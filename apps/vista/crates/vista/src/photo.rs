//! A picture that can be changed: the viewer with a toolbar over it to turn, flip, crop, adjust,
//! resize and draw on the picture, with every step undoable.
//!
//! The picture being edited is a `Raster` (plain pixels, in `vista-core`); each change makes the
//! next one in a short history, so undo is a step back.

use std::path::Path;

use nodalix_nui::theme::{row_fill, Look};
use nodalix_nui::ui::{
    self, vec2, Align2, Color32, CornerRadius, Id, Key, PopupCloseBehavior, Rect, Stroke,
    StrokeKind, Ui,
};
use nodalix_nui::widgets;
use vista_core::raster::{crop_area, Adjust, Flip, Raster, Turn};

use crate::i18n::tr;
use crate::picture::{self, Placed, Zoom};
use crate::pixels::{self, Shape};

/// Snapshots of the picture kept for undo, as a whole: more than this and the oldest go.
const HISTORY_BYTES: usize = 600 * 1024 * 1024;
/// A crop smaller than this many pixels either way is not one.
const MIN_CROP: usize = 8;
/// The largest side a picture can be resized to.
const MAX_SIDE: u32 = 20_000;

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

struct History {
    steps: Vec<Raster>,
    at: usize,
    /// The step that is on disk, or none when it is gone from the history.
    saved: Option<usize>,
}

impl History {
    fn new(first: Raster) -> Self {
        Self {
            steps: vec![first],
            at: 0,
            saved: Some(0),
        }
    }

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

/// A word being typed on the picture.
struct Draft {
    at: (f64, f64),
    text: String,
    focus: bool,
}

struct Size {
    width: u32,
    height: u32,
    keep: bool,
}

pub struct Photo {
    history: History,
    texture: Option<ui::TextureHandle>,
    /// The picture as the sliders would leave it, while they are open.
    preview: Option<(Adjust, ui::TextureHandle)>,
    pub zoom: Zoom,
    pub editing: bool,
    tool: Tool,
    ink: Color32,
    /// The drag in progress, in picture pixels.
    points: Vec<(f64, f64)>,
    /// The crop drawn and not yet applied.
    crop: Option<Corners>,
    draft: Option<Draft>,
    adjust: Adjust,
    size: Size,
}

impl Photo {
    pub fn new(raster: Raster) -> Self {
        Self {
            history: History::new(raster),
            texture: None,
            preview: None,
            zoom: Zoom::default(),
            editing: false,
            tool: Tool::Move,
            ink: Color32::from_rgb(230, 31, 26),
            points: Vec::new(),
            crop: None,
            draft: None,
            adjust: Adjust {
                brightness: 0.0,
                contrast: 0.0,
                saturation: 0.0,
            },
            size: Size {
                width: 1,
                height: 1,
                keep: true,
            },
        }
    }

    pub fn raster(&self) -> &Raster {
        self.history.current()
    }

    /// The picture's size in pixels.
    pub fn size(&self) -> (usize, usize) {
        (self.raster().width(), self.raster().height())
    }

    pub fn is_modified(&self) -> bool {
        self.history.saved != Some(self.history.at)
    }

    pub fn can_undo(&self) -> bool {
        self.history.at > 0
    }

    pub fn can_redo(&self) -> bool {
        self.history.at + 1 < self.history.steps.len()
    }

    pub fn forget_changes(&mut self) {
        self.history.saved = Some(self.history.at);
    }

    pub fn saved(&mut self) {
        self.forget_changes();
    }

    /// True while a word is being typed on the picture.
    pub fn is_typing(&self) -> bool {
        self.draft.is_some()
    }

    /// Takes the word being typed away.
    pub fn stop_typing(&mut self) {
        self.draft = None;
    }

    /// Whether a file called this can be written with the picture's pixels.
    pub fn can_write(path: &Path) -> bool {
        pixels::format_of(path).is_some()
    }

    fn changed(&mut self) {
        self.texture = None;
        self.preview = None;
        self.crop = None;
        self.points.clear();
    }

    /// Makes the next step of the history from the current picture and shows it.
    fn change(&mut self, make: impl FnOnce(&Raster) -> Option<Raster>) {
        if let Some(next) = make(self.history.current()) {
            self.history.push(next);
            self.changed();
        }
    }

    pub fn undo(&mut self) {
        if self.can_undo() {
            self.history.at -= 1;
            self.changed();
        }
    }

    pub fn redo(&mut self) {
        if self.can_redo() {
            self.history.at += 1;
            self.changed();
        }
    }

    pub fn set_editing(&mut self, on: bool) {
        self.editing = on;
        if !on {
            self.pick(Tool::Move);
        }
    }

    fn pick(&mut self, tool: Tool) {
        self.tool = tool;
        self.crop = None;
        self.draft = None;
        self.points.clear();
    }

    fn ink(&self) -> pixels::Ink {
        self.ink.to_srgba_unmultiplied()
    }

    // ----- drawing on the screen -------------------------------------------------------------

    pub fn show(&mut self, ui: &mut Ui, look: &Look) {
        if self.editing {
            self.bar(ui, look);
        }
        ui.painter().rect_filled(
            ui.available_rect_before_wrap(),
            CornerRadius::ZERO,
            look.color(look.palette.surface_sunken),
        );
        let size = self.size();
        if self.texture.is_none() {
            self.texture = Some(picture::texture(ui.ctx(), "vista-picture", self.raster()));
        }
        let Some(texture) = self
            .preview
            .as_ref()
            .map(|(_, t)| t.clone())
            .or_else(|| self.texture.clone())
        else {
            return;
        };
        let placed = self.zoom.show(ui, &texture, size, self.tool == Tool::Move);
        let response = placed.response.clone().on_hover_cursor(match self.tool {
            Tool::Move => ui::CursorIcon::Default,
            Tool::Text => ui::CursorIcon::Text,
            _ => ui::CursorIcon::Crosshair,
        });
        let enabled = ui.is_enabled();
        response.widget_info(|| ui::WidgetInfo::labeled(ui::Role::Image, enabled, tr("Picture")));
        self.pointer(ui, &placed);
        self.paint_over(ui, &placed);
        self.typed(ui, look, &placed);
    }

    fn pointer(&mut self, ui: &Ui, placed: &Placed) {
        if self.tool == Tool::Move {
            return;
        }
        let response = &placed.response;
        if self.tool == Tool::Text {
            if let Some(at) = response
                .interact_pointer_pos()
                .filter(|_| response.clicked())
            {
                self.draft = Some(Draft {
                    at: placed.to_picture(at),
                    text: String::new(),
                    focus: true,
                });
            }
            return;
        }
        if response.drag_started() {
            let from = ui.input(|i| i.pointer.press_origin());
            self.points = from.map(|p| placed.to_picture(p)).into_iter().collect();
            self.crop = None;
        }
        let at = response
            .interact_pointer_pos()
            .map(|p| placed.to_picture(p));
        if response.dragged() {
            if let Some(at) = at {
                if self.tool != Tool::Pen {
                    self.points.truncate(1);
                }
                self.points.push(at);
            }
        }
        if response.drag_stopped() {
            if let Some(at) = at {
                if self.tool != Tool::Pen {
                    self.points.truncate(1);
                }
                self.points.push(at);
            }
            self.finish();
        }
    }

    /// The mark the drag stands for, if it is long enough to be one.
    fn shape(&self) -> Option<Shape> {
        let (&start, &end) = (self.points.first()?, self.points.last()?);
        let moved = (end.0 - start.0).hypot(end.1 - start.1);
        match self.tool {
            Tool::Pen if self.points.len() > 1 => Some(Shape::Pen(self.points.clone())),
            Tool::Arrow if moved > 2.0 => Some(Shape::Arrow(start, end)),
            Tool::Rectangle if moved > 2.0 => Some(Shape::Rectangle(start, end)),
            Tool::Ellipse if moved > 2.0 => Some(Shape::Ellipse(start, end)),
            _ => None,
        }
    }

    fn finish(&mut self) {
        if self.tool == Tool::Crop {
            if let (Some(&start), Some(&end)) = (self.points.first(), self.points.last()) {
                if (end.0 - start.0).hypot(end.1 - start.1) > 2.0 {
                    self.crop = Some((start, end));
                }
            }
        } else if let Some(shape) = self.shape() {
            let ink = self.ink();
            self.change(|r| pixels::draw(r, &shape, ink));
        }
        self.points.clear();
    }

    fn crop_rect(&self) -> Option<(usize, usize, usize, usize)> {
        let (a, b) = self.crop?;
        crop_area(a, b, self.size(), MIN_CROP)
    }

    fn commit_crop(&mut self) {
        if let Some((x, y, w, h)) = self.crop_rect() {
            self.change(|r| r.cropped(x, y, w, h));
        }
        self.pick(Tool::Move);
    }

    /// The crop and the mark being drawn, over the picture.
    fn paint_over(&self, ui: &Ui, placed: &Placed) {
        let painter = ui.painter_at(placed.response.rect);
        let white = Stroke::new(1.5, Color32::from_white_alpha(240));
        if let Some((a, b)) = self.crop {
            let inside =
                Rect::from_two_pos(placed.to_screen(a), placed.to_screen(b)).intersect(placed.rect);
            let dim = Color32::from_black_alpha(128);
            let all = placed.rect;
            for part in [
                Rect::from_min_max(all.min, ui::pos2(all.right(), inside.top())),
                Rect::from_min_max(ui::pos2(all.left(), inside.bottom()), all.max),
                Rect::from_min_max(
                    ui::pos2(all.left(), inside.top()),
                    ui::pos2(inside.left(), inside.bottom()),
                ),
                Rect::from_min_max(
                    ui::pos2(inside.right(), inside.top()),
                    ui::pos2(all.right(), inside.bottom()),
                ),
            ] {
                painter.rect_filled(part, CornerRadius::ZERO, dim);
            }
            painter.rect_stroke(inside, CornerRadius::ZERO, white, StrokeKind::Middle);
        }
        let (Some(&start), Some(&end)) = (self.points.first(), self.points.last()) else {
            return;
        };
        if self.tool == Tool::Crop {
            let drawn = Rect::from_two_pos(placed.to_screen(start), placed.to_screen(end));
            painter.rect_stroke(drawn, CornerRadius::ZERO, white, StrokeKind::Middle);
            return;
        }
        let (w, h) = self.size();
        let width = pixels::stroke_for(w, h) as f32 * placed.scale;
        let stroke = Stroke::new(width, self.ink);
        match self.shape() {
            Some(Shape::Pen(points)) => {
                painter.line(
                    points.iter().map(|&p| placed.to_screen(p)).collect(),
                    stroke,
                );
            }
            Some(Shape::Arrow(from, to)) => {
                painter.line_segment([placed.to_screen(from), placed.to_screen(to)], stroke);
                let size = pixels::stroke_for(w, h) * 5.0;
                if let Some([a, b]) = vista_core::raster::arrow_barbs(from, to, size) {
                    let tip = placed.to_screen(to);
                    painter.line(vec![placed.to_screen(a), tip, placed.to_screen(b)], stroke);
                }
            }
            Some(Shape::Rectangle(a, b)) => {
                painter.rect_stroke(
                    Rect::from_two_pos(placed.to_screen(a), placed.to_screen(b)),
                    CornerRadius::ZERO,
                    stroke,
                    StrokeKind::Middle,
                );
            }
            Some(Shape::Ellipse(a, b)) => {
                let around = Rect::from_two_pos(placed.to_screen(a), placed.to_screen(b));
                painter.add(ui::epaint::EllipseShape::stroke(
                    around.center(),
                    around.size() / 2.0,
                    stroke,
                ));
            }
            _ => {}
        }
    }

    /// The little field where the word is typed.
    fn typed(&mut self, ui: &Ui, look: &Look, placed: &Placed) {
        let ink = self.ink();
        let Some(draft) = &mut self.draft else { return };
        let at = placed.to_screen(draft.at);
        let mut done = false;
        let mut leave = false;
        ui::Area::new(Id::unique("vista-picture-text"))
            .fixed_pos(at)
            .order(ui::Order::Foreground)
            .constrain_to(ui.ctx().content_rect())
            .show(ui.ctx(), |ui| {
                ui::Frame::popup(ui.style()).show(ui, |ui| {
                    let field = nodalix_nui::forms::field(ui, look, &mut draft.text, tr("Text"), 1);
                    if std::mem::take(&mut draft.focus) {
                        field.request_focus();
                    }
                    done = nodalix_nui::forms::enter(ui, &field);
                    leave = ui.input(|i| i.key_pressed(Key::Escape));
                });
            });
        if done {
            let (at, text) = (draft.at, draft.text.trim().to_string());
            self.draft = None;
            if !text.is_empty() {
                self.change(|r| pixels::draw(r, &Shape::Text(at, text), ink));
            }
        } else if leave {
            self.draft = None;
        }
    }

    // ----- the toolbar -----------------------------------------------------------------------

    fn bar(&mut self, ui: &mut Ui, look: &Look) {
        let frame = ui::Frame::NONE.inner_margin(ui::Margin::symmetric(8, 6));
        frame.show(ui, |ui| {
            // On a narrow window the toolbar scrolls sideways.
            ui::ScrollArea::horizontal()
                .id_salt("vista-photo-bar")
                .show(ui, |ui| {
                    ui.horizontal(|ui| self.tools(ui, look));
                });
        });
    }

    fn tools(&mut self, ui: &mut Ui, look: &Look) {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (icon, tip, turn) in [
            ("rotate-ccw", "Rotate left", Turn::Left),
            ("rotate", "Rotate right", Turn::Right),
        ] {
            if widgets::icon_button(ui, look, icon, tr(tip)).clicked() {
                self.change(|r| Some(r.turned(turn)));
            }
        }
        for (icon, tip, flip) in [
            ("flip", "Flip horizontally", Flip::Horizontal),
            ("flip-vertical", "Flip vertically", Flip::Vertical),
        ] {
            if widgets::icon_button(ui, look, icon, tr(tip)).clicked() {
                self.change(|r| Some(r.flipped(flip)));
            }
        }
        ui.add_space(10.0);
        for (tool, label) in [
            (Tool::Crop, "Crop"),
            (Tool::Pen, "Pen"),
            (Tool::Arrow, "Arrow"),
            (Tool::Rectangle, "Box"),
            (Tool::Ellipse, "Oval"),
            (Tool::Text, "Text"),
        ] {
            if choice(ui, look, tr(label), self.tool == tool).clicked() {
                let next = if self.tool == tool { Tool::Move } else { tool };
                self.pick(next);
            }
        }
        ui.add_space(10.0);
        ui.color_edit_button_srgba(&mut self.ink)
            .on_hover_text(tr("Colour"));
        if self.crop_rect().is_some() && choice(ui, look, tr("Apply crop"), true).clicked() {
            self.commit_crop();
        }
        ui.add_space(10.0);
        self.adjust_popup(ui, look);
        self.resize_popup(ui, look);
        ui.add_space(10.0);
        ui.add_enabled_ui(self.can_undo(), |ui| {
            if widgets::icon_button(ui, look, "undo", tr("Undo")).clicked() {
                self.undo();
            }
        });
        ui.add_enabled_ui(self.can_redo(), |ui| {
            if widgets::icon_button(ui, look, "redo", tr("Redo")).clicked() {
                self.redo();
            }
        });
    }

    fn adjust_popup(&mut self, ui: &mut Ui, look: &Look) {
        let button = choice(ui, look, tr("Adjust"), false);
        let mut apply = false;
        let shown = ui::Popup::from_toggle_button_response(&button)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(look.size(240.0));
                let by = &mut self.adjust;
                for (label, value) in [
                    ("Brightness", &mut by.brightness),
                    ("Contrast", &mut by.contrast),
                    ("Saturation", &mut by.saturation),
                ] {
                    ui.label(tr(label));
                    let mut percent = (*value * 100.0).round();
                    let slider = ui::Slider::new(&mut percent, -100.0..=100.0).integer();
                    let response = ui.add(slider);
                    let enabled = ui.is_enabled();
                    response.widget_info(|| ui::WidgetInfo::slider(enabled, percent, tr(label)));
                    *value = percent / 100.0;
                }
                ui.add_space(6.0);
                ui.with_layout(ui::Layout::right_to_left(ui::Align::Center), |ui| {
                    if choice(ui, look, tr("Apply"), true).clicked() {
                        apply = true;
                        ui.close();
                    }
                    if choice(ui, look, tr("Reset"), false).clicked() {
                        by.brightness = 0.0;
                        by.contrast = 0.0;
                        by.saturation = 0.0;
                    }
                });
            });
        let by = self.adjust;
        if apply {
            self.change(|r| Some(r.adjusted(&by)));
        }
        if apply || shown.is_none() {
            // Closed without applying: back to the picture as it is.
            self.adjust = Adjust {
                brightness: 0.0,
                contrast: 0.0,
                saturation: 0.0,
            };
            self.preview = None;
        } else if self.preview.as_ref().is_none_or(|(shown, _)| *shown != by) {
            // While a slider moves the picture shown is a smaller copy, changed.
            self.preview = (!by.is_neutral()).then(|| {
                let small = pixels::shrunk(self.raster()).adjusted(&by);
                (by, picture::texture(ui.ctx(), "vista-preview", &small))
            });
        }
    }

    fn resize_popup(&mut self, ui: &mut Ui, look: &Look) {
        let button = choice(ui, look, tr("Resize"), false);
        let (w, h) = self.size();
        if button.clicked() {
            self.size.width = w as u32;
            self.size.height = h as u32;
        }
        let mut apply = false;
        ui::Popup::from_toggle_button_response(&button)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(look.size(230.0));
                let ratio = w as f32 / h.max(1) as f32;
                let size = &mut self.size;
                for wide in [true, false] {
                    ui.horizontal(|ui| {
                        let label = tr(if wide { "Width" } else { "Height" });
                        ui.label(label);
                        let value = if wide {
                            &mut size.width
                        } else {
                            &mut size.height
                        };
                        let response =
                            ui.add(ui::DragValue::new(value).range(1..=MAX_SIDE).suffix(" px"));
                        let changed = response.changed();
                        let now = f64::from(*value);
                        let enabled = ui.is_enabled();
                        response.widget_info(|| ui::WidgetInfo::drag_value(enabled, now));
                        if changed && size.keep {
                            if wide {
                                size.height = (size.width as f32 / ratio).round().max(1.0) as u32;
                            } else {
                                size.width = (size.height as f32 * ratio).round().max(1.0) as u32;
                            }
                        }
                    });
                }
                ui.checkbox(&mut size.keep, tr("Keep the proportions"));
                ui.add_space(6.0);
                ui.with_layout(ui::Layout::right_to_left(ui::Align::Center), |ui| {
                    if choice(ui, look, tr("Apply"), true).clicked() {
                        apply = true;
                        ui.close();
                    }
                });
            });
        if apply {
            let (w, h) = (self.size.width as i32, self.size.height as i32);
            self.change(|r| pixels::resized(r, w, h));
        }
    }
}

/// A button with words that can be left pressed.
pub fn choice(ui: &mut Ui, look: &Look, label: &str, on: bool) -> ui::Response {
    let font = look.medium(13.0);
    let text = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, look.ink());
    let size = vec2(text.size().x + 20.0, 32.0);
    let (rect, response) = ui.allocate_exact_size(size, ui::Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| ui::WidgetInfo::selected(ui::Role::Button, enabled, on, label));
    let hover = ui
        .ctx()
        .animate_bool_responsive(response.id, response.hovered() || response.has_focus());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(9), row_fill(look, hover, on));
    let at = Align2::CENTER_CENTER.anchor_size(rect.center(), text.size());
    ui.painter().galley(
        at.min,
        text,
        if enabled { look.ink() } else { look.faint() },
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(value: u8) -> Raster {
        Raster::new(1, 1, vec![value, 0, 0, 255]).expect("a picture")
    }

    #[test]
    fn a_new_step_cuts_off_what_was_undone() {
        let mut h = History::new(flat(0));
        h.push(flat(1));
        h.push(flat(2));
        assert_eq!((h.steps.len(), h.at), (3, 2));
        h.at = 0;
        h.push(flat(9));
        assert_eq!((h.steps.len(), h.at), (2, 1));
        assert_eq!(h.current().rgba()[0], 9);
    }

    #[test]
    fn the_saved_step_is_forgotten_when_it_is_cut_off() {
        let mut h = History::new(flat(0));
        h.push(flat(1));
        h.saved = Some(1);
        h.at = 0;
        h.push(flat(2));
        assert_eq!(h.saved, None);
    }
}
