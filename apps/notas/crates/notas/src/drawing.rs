//! Drawing on a note: the strokes are painted over the room their line keeps, and drawn there with
//! the pointer or a pen.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use nodalix_nui::theme::{self, Look};
use nodalix_nui::ui::{
    self, pos2, vec2, Color32, Id, Key, Modifiers, Pos2, Rect, Role, Sense, Shape, Stroke, Ui,
    WidgetInfo,
};
use nodalix_nui::widgets;
use notas_core::ink::{self, Drawing, Pen, WIDTH};

use crate::i18n::tr;

/// How far around the pointer the eraser reaches.
const RUBBER: f32 = 10.0;
/// Room the drawing being drawn on keeps under it for its pens.
pub const BAR: f32 = 52.0;
/// Strokes that can be taken back.
const UNDONE: usize = 100;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Pen(Pen),
    Eraser,
}

/// The drawing being drawn on.
struct Editing {
    path: PathBuf,
    undo: Vec<Drawing>,
    /// The press now held is drawing or erasing.
    down: bool,
    unsaved: bool,
}

struct Known {
    modified: Option<SystemTime>,
    drawing: Option<Drawing>,
}

pub struct Board {
    known: HashMap<PathBuf, Known>,
    editing: Option<Editing>,
    tool: Tool,
    /// Why a drawing could not be written.
    pub failed: Option<String>,
}

impl Default for Board {
    fn default() -> Self {
        Self {
            known: HashMap::new(),
            editing: None,
            tool: Tool::Pen(Pen::Ink),
            failed: None,
        }
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn name(pen: Pen) -> &'static str {
    match pen {
        Pen::Ink => tr("Pen"),
        Pen::Red => tr("Red pen"),
        Pen::Green => tr("Green pen"),
        Pen::Blue => tr("Blue pen"),
        Pen::Marker => tr("Highlighter"),
    }
}

fn colour(look: &Look, pen: Pen) -> Color32 {
    let solid = pen
        .rgb()
        .map_or_else(|| look.ink(), |[r, g, b]| Color32::from_rgb(r, g, b));
    solid.gamma_multiply(pen.opacity())
}

fn paint_strokes(ui: &Ui, look: &Look, drawing: &Drawing, rect: Rect) {
    let scale = rect.width() / WIDTH;
    let painter = ui.painter_at(rect);
    for stroke in &drawing.strokes {
        let at = |[x, y]: [f32; 2]| pos2(rect.left() + x * scale, rect.top() + y * scale);
        let ink = colour(look, stroke.pen);
        let width = stroke.pen.width() * scale;
        let points: Vec<Pos2> = stroke.points.iter().copied().map(at).collect();
        // Round ends; a see-through pen would show them twice.
        if stroke.pen.opacity() >= 1.0 || points.len() == 1 {
            for end in [points.first(), points.last()].into_iter().flatten() {
                painter.circle_filled(*end, width / 2.0, ink);
            }
        }
        if points.len() > 1 {
            painter.add(Shape::line(points, Stroke::new(width, ink)));
        }
    }
}

impl Board {
    /// The drawing in `path`, read again when the file has changed. `None` for a file that is not
    /// a drawing made here.
    pub fn get(&mut self, path: &Path) -> Option<&Drawing> {
        let held = self.editing.as_ref().is_some_and(|e| e.path == path);
        if !held || !self.known.contains_key(path) {
            let now = modified(path);
            if self.known.get(path).is_none_or(|k| k.modified != now) {
                self.known.insert(
                    path.to_path_buf(),
                    Known {
                        modified: now,
                        drawing: Drawing::read(path),
                    },
                );
            }
        }
        self.known.get(path)?.drawing.as_ref()
    }

    pub fn is_editing(&self, path: &Path) -> bool {
        self.editing.as_ref().is_some_and(|e| e.path == path)
    }

    pub fn start(&mut self, path: &Path) {
        self.done();
        self.editing = Some(Editing {
            path: path.to_path_buf(),
            undo: Vec::new(),
            down: false,
            unsaved: false,
        });
    }

    /// Stops drawing, keeping what was drawn.
    pub fn done(&mut self) {
        self.save();
        self.editing = None;
    }

    /// Stops drawing when the drawing being drawn on is no longer shown.
    pub fn keep_only(&mut self, shown: impl Fn(&Path) -> bool) {
        if self.editing.as_ref().is_some_and(|e| !shown(&e.path)) {
            self.done();
        }
    }

    pub fn forget(&mut self) {
        self.done();
        self.known.clear();
    }

    fn save(&mut self) {
        let Some(editing) = self.editing.as_mut().filter(|e| e.unsaved) else {
            return;
        };
        let Some(known) = self.known.get_mut(&editing.path) else {
            return;
        };
        let Some(drawing) = &known.drawing else {
            return;
        };
        match drawing.save(&editing.path) {
            Ok(()) => {
                editing.unsaved = false;
                known.modified = modified(&editing.path);
            }
            Err(error) => self.failed = Some(error.to_string()),
        }
    }

    fn undo(&mut self) {
        let Some(editing) = self.editing.as_mut() else {
            return;
        };
        let Some(before) = editing.undo.pop() else {
            return;
        };
        editing.unsaved = true;
        if let Some(known) = self.known.get_mut(&editing.path) {
            known.drawing = Some(before);
        }
        self.save();
    }

    /// The keys of a drawing being drawn on, taken before the text sees them.
    pub fn keys(&mut self, ui: &mut Ui) {
        if self.editing.is_none() {
            return;
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z)) {
            self.undo();
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.done();
        }
    }

    /// Paints the drawing of `path` in `rect` and takes what is drawn on it. A click starts
    /// drawing on it; `true` when that happens.
    pub fn show(&mut self, ui: &mut Ui, look: &Look, id: Id, path: &Path, rect: Rect) -> bool {
        let editing = self.is_editing(path);
        let sense = if editing {
            Sense::click_and_drag()
        } else {
            Sense::click()
        };
        let response = ui.interact(rect, id, sense);
        let label = if editing {
            tr("Drawing")
        } else {
            tr("Draw on it")
        };
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
        let mut started = false;
        if editing {
            self.draw(ui, path, rect, &response);
        } else if response.clicked() {
            self.start(path);
            started = true;
        }
        let empty = self.get(path).is_none_or(|d| d.strokes.is_empty());
        let border = if editing {
            theme::focus_ring(look)
        } else {
            Stroke::new(1.0, look.color(look.palette.border_subtle))
        };
        if editing || empty || response.hovered() {
            ui.painter()
                .rect_stroke(rect, 10.0, border, ui::StrokeKind::Inside);
        }
        if empty && !editing {
            ui.painter().text(
                rect.center(),
                ui::Align2::CENTER_CENTER,
                tr("Click to draw"),
                look.regular(13.0),
                look.faint(),
            );
        }
        if let Some(drawing) = self.get(path) {
            paint_strokes(ui, look, drawing, rect);
        }
        if response.hovered() {
            ui.ctx().set_cursor_icon(if editing {
                ui::CursorIcon::Crosshair
            } else {
                ui::CursorIcon::PointingHand
            });
        }
        if self.is_editing(path) {
            self.tools(ui, look, rect);
        }
        started
    }

    fn draw(&mut self, ui: &Ui, path: &Path, rect: Rect, response: &ui::Response) {
        let tool = self.tool;
        let (held, pressed_at, moves) = ui.input(|i| {
            let moves: Vec<Pos2> = i
                .events
                .iter()
                .filter_map(|e| match e {
                    ui::Event::PointerMoved(pos) => Some(*pos),
                    _ => None,
                })
                .collect();
            (i.pointer.primary_down(), i.pointer.press_origin(), moves)
        });
        let on = response.is_pointer_button_down_on() && held;
        let dot = response.clicked();
        let Some(editing) = self.editing.as_mut() else {
            return;
        };
        let Some(drawing) = self.known.get_mut(path).and_then(|k| k.drawing.as_mut()) else {
            return;
        };
        let scale = rect.width() / WIDTH;
        let inside = |pos: Pos2| {
            [
                ((pos.x - rect.left()) / scale).clamp(0.0, WIDTH),
                ((pos.y - rect.top()) / scale).clamp(0.0, ink::TALLEST),
            ]
        };
        let mut points: Vec<[f32; 2]> = Vec::new();
        let begins = (on || dot) && !editing.down;
        if begins {
            editing.undo.push(drawing.clone());
            if editing.undo.len() > UNDONE {
                editing.undo.remove(0);
            }
            let start = pressed_at.or_else(|| response.interact_pointer_pos());
            points.extend(start.map(inside));
            if let Tool::Pen(pen) = tool {
                if let Some(first) = points.first().copied() {
                    drawing.strokes.push(ink::Stroke {
                        pen,
                        points: vec![first],
                    });
                    editing.unsaved = true;
                }
            }
            editing.down = true;
        }
        if on {
            points.extend(moves.into_iter().map(inside));
            points.extend(response.interact_pointer_pos().map(inside));
        }
        for point in points {
            match tool {
                Tool::Pen(_) => {
                    if let Some(stroke) = drawing.strokes.last_mut() {
                        let far = stroke
                            .points
                            .last()
                            .is_none_or(|l| (l[0] - point[0]).hypot(l[1] - point[1]) >= 1.0);
                        if far {
                            stroke.points.push(point);
                        }
                    }
                    drawing.grow(point[1]);
                }
                Tool::Eraser => editing.unsaved |= drawing.erase(point, RUBBER),
            }
        }
        if editing.down && !on {
            editing.down = false;
            // A press that changed nothing is nothing to take back.
            if editing.undo.last() == Some(drawing) {
                editing.undo.pop();
            }
            self.save();
        }
    }

    /// The pens, the eraser and the way out, under the drawing.
    fn tools(&mut self, ui: &mut Ui, look: &Look, rect: Rect) {
        let mut undo = false;
        let mut done = false;
        let can_undo = self.editing.as_ref().is_some_and(|e| !e.undo.is_empty());
        ui::Area::new(Id::unique("drawing tools"))
            .order(ui::Order::Foreground)
            .fixed_pos(pos2(rect.left(), rect.bottom() + 6.0))
            .show(ui.ctx(), |ui| {
                ui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        for pen in Pen::ALL {
                            if swatch(ui, look, pen, self.tool == Tool::Pen(pen)) {
                                self.tool = Tool::Pen(pen);
                            }
                        }
                        ui.separator();
                        let rubbing = self.tool == Tool::Eraser;
                        let place = ui.painter().add(Shape::Noop);
                        let eraser = widgets::icon_button(ui, look, "eraser", tr("Eraser"));
                        if rubbing {
                            let fill = theme::row_fill(look, 0.0, true);
                            ui.painter()
                                .set(place, Shape::rect_filled(eraser.rect, 8.0, fill));
                        }
                        if eraser.clicked() {
                            self.tool = Tool::Eraser;
                        }
                        ui.add_enabled_ui(can_undo, |ui| {
                            undo = widgets::icon_button(ui, look, "rotate-ccw", tr("Undo stroke"))
                                .clicked();
                        });
                        done = widgets::icon_button(ui, look, "check", tr("Done")).clicked();
                    });
                });
            });
        if undo {
            self.undo();
        }
        if done {
            self.done();
        }
    }
}

fn swatch(ui: &mut Ui, look: &Look, pen: Pen, chosen: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(30.0, 34.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, chosen, name(pen)));
    if chosen {
        let ring = Stroke::new(2.0, look.color(look.palette.border_focus));
        ui.painter().circle_stroke(rect.center(), 12.0, ring);
    }
    let radius = if pen == Pen::Marker { 9.0 } else { 7.0 };
    ui.painter()
        .circle_filled(rect.center(), radius, colour(look, pen));
    response.on_hover_text(name(pen)).clicked()
}
