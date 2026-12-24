//! The map itself: OpenStreetMap's tiles, pins and a line for routes. It is dragged and thrown,
//! zoomed around the pointer, and flies to where it is sent.

use std::collections::{HashMap, HashSet};

use mapas_core::mercator::{self, Tile};
use mapas_core::route;
use nodalix_nui::theme::{focus_ring, Look};
use nodalix_nui::ui::{
    self, pos2, vec2, Color32, CornerRadius, Id, Pos2, Rect, Role, Sense, Shape, Stroke, Ui, Vec2,
    WidgetInfo,
};

use crate::i18n::tr;

/// Tiles asked for at once; OpenStreetMap asks apps to be gentle.
const ASKING: usize = 8;
/// Pictures kept on the graphics card.
const KEPT: usize = 384;
/// Seconds before a tile that could not be had is asked for again.
const RETRY: f64 = 20.0;
const MIN_ZOOM: f64 = 2.0;
const MAX_ZOOM: f64 = 19.0;

/// What a pin marks.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pin {
    /// A chosen place or a route's end.
    Place,
    /// Where the computer is, or where a route starts.
    Spot,
}

/// What goes over the tiles.
#[derive(Default)]
pub struct Scene {
    pub pins: Vec<(Pin, f64, f64)>,
    /// A route, as latitudes and longitudes.
    pub line: Vec<(f64, f64)>,
    /// The points from the left that are under the panel.
    pub covered: f32,
}

/// A view: what is at the middle, in the square of the world, and how close.
#[derive(Clone, Copy)]
struct View {
    centre: (f64, f64),
    zoom: f64,
}

struct Flight {
    from: View,
    to: View,
    start: Option<f64>,
    seconds: f64,
    /// How far the view pulls back on the way, in zoom levels.
    dip: f64,
}

struct Kept {
    texture: ui::TextureHandle,
    used: u64,
}

/// What the person did on the map.
pub enum Asked {
    /// What is at this point: a right click, or a long press.
    Point(f64, f64),
    Credit,
}

pub struct Map {
    view: View,
    flight: Option<Flight>,
    velocity: Vec2,
    tiles: HashMap<Tile, Kept>,
    waiting: HashSet<Tile>,
    failed: HashMap<Tile, f64>,
    frame: u64,
    /// The part of the window not covered by the panel, as last shown.
    seen: Vec2,
    /// Whether there are tiles to draw.
    pub on: bool,
}

fn eased(t: f64) -> f64 {
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// Pixels across the whole world at a zoom.
fn scale(zoom: f64) -> f64 {
    256.0 * zoom.exp2()
}

impl Map {
    pub fn new(on: bool) -> Self {
        Self {
            view: View {
                centre: mercator::project(40.0, -3.5),
                zoom: 5.5,
            },
            flight: None,
            velocity: Vec2::ZERO,
            tiles: HashMap::new(),
            waiting: HashSet::new(),
            failed: HashMap::new(),
            frame: 0,
            seen: vec2(640.0, 640.0),
            on,
        }
    }

    /// Latitude, longitude and zoom of where it is, or of where it is flying to.
    pub fn centre(&self) -> (f64, f64, f64) {
        let view = self.flight.as_ref().map_or(self.view, |f| f.to);
        let (latitude, longitude) = mercator::unproject(view.centre.0, view.centre.1);
        (latitude, longitude, view.zoom)
    }

    /// Jumps there, without the journey.
    pub fn place(&mut self, latitude: f64, longitude: f64, zoom: f64) {
        self.flight = None;
        self.velocity = Vec2::ZERO;
        self.view = View {
            centre: mercator::project(latitude, longitude),
            zoom: zoom.clamp(MIN_ZOOM, MAX_ZOOM),
        };
    }

    pub fn go(&mut self, latitude: f64, longitude: f64, zoom: f64) {
        self.fly(View {
            centre: mercator::project(latitude, longitude),
            zoom: zoom.clamp(MIN_ZOOM, MAX_ZOOM),
        });
    }

    fn fly(&mut self, to: View) {
        let from = self.view;
        let apart = (to.centre.0 - from.centre.0).hypot(to.centre.1 - from.centre.1);
        // Far apart at this closeness, the view pulls back to show the way.
        let screens = apart * scale(from.zoom.min(to.zoom)) / f64::from(self.seen.x.max(1.0));
        let dip = if screens > 1.0 {
            screens.log2().min(8.0)
        } else {
            0.0
        };
        self.velocity = Vec2::ZERO;
        self.flight = Some(Flight {
            from,
            to,
            start: None,
            seconds: (0.35 + dip * 0.18).min(1.6),
            dip,
        });
    }

    pub fn zoom_by(&mut self, by: f64) {
        let (latitude, longitude, zoom) = self.centre();
        self.go(latitude, longitude, zoom + by);
    }

    /// Moves a step to one side, up or down: `x` and `y` are -1, 0 or 1.
    pub fn pan(&mut self, x: f32, y: f32) {
        self.flight = None;
        self.velocity = Vec2::ZERO;
        self.shift(vec2(-x, -y) * 80.0);
    }

    /// Shows the whole of a line.
    pub fn frame(&mut self, line: &[(f64, f64)]) {
        let Some(bounds) = route::bounds(line) else {
            return;
        };
        let (south, west, north, east) = bounds;
        let zoom = route::fitting_zoom(bounds, f64::from(self.seen.x), f64::from(self.seen.y));
        self.go((south + north) / 2.0, (west + east) / 2.0, zoom);
    }

    /// Takes a tile that was asked for.
    pub fn receive(&mut self, ctx: &ui::Context, tile: Tile, image: Option<ui::ColorImage>) {
        self.waiting.remove(&tile);
        match image {
            Some(image) => {
                let (z, x, y) = tile;
                let texture = ctx.load_texture(
                    format!("tile {z}/{x}/{y}"),
                    image,
                    ui::TextureOptions::LINEAR,
                );
                let used = self.frame;
                self.tiles.insert(tile, Kept { texture, used });
                self.failed.remove(&tile);
            }
            None => {
                self.failed.insert(tile, ctx.input(|i| i.time));
            }
        }
        while self.tiles.len() > KEPT {
            let oldest = self
                .tiles
                .iter()
                .min_by_key(|(_, k)| k.used)
                .map(|(t, _)| *t);
            let Some(oldest) = oldest else { break };
            self.tiles.remove(&oldest);
        }
    }

    /// Moves the view on: the flight under way, or the throw that was given to it.
    fn advance(&mut self, ui: &Ui, moving: bool, smooth: bool) {
        let (time, dt) = ui.input(|i| (i.time, f64::from(i.stable_dt.min(0.1))));
        if let Some(flight) = &mut self.flight {
            let start = *flight.start.get_or_insert(time);
            let t = if smooth {
                ((time - start) / flight.seconds).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let at = eased(t);
            let lerp = |a: f64, b: f64| a + (b - a) * at;
            self.view = View {
                centre: (
                    lerp(flight.from.centre.0, flight.to.centre.0),
                    lerp(flight.from.centre.1, flight.to.centre.1),
                ),
                zoom: (lerp(flight.from.zoom, flight.to.zoom)
                    - flight.dip * (std::f64::consts::PI * t).sin())
                .max(MIN_ZOOM),
            };
            if t >= 1.0 {
                self.view = flight.to;
                self.flight = None;
            }
            ui.ctx().request_repaint();
        } else if !moving && self.velocity != Vec2::ZERO {
            self.shift(self.velocity * dt as f32);
            self.velocity *= (-dt * 5.0).exp() as f32;
            if self.velocity.length() < 10.0 {
                self.velocity = Vec2::ZERO;
            }
            ui.ctx().request_repaint();
        }
    }

    /// Moves the world by so many points of the screen.
    fn shift(&mut self, by: Vec2) {
        let scale = scale(self.view.zoom);
        let (x, y) = self.view.centre;
        self.view.centre = (
            (x - f64::from(by.x) / scale).rem_euclid(1.0),
            (y - f64::from(by.y) / scale).clamp(0.0, 1.0),
        );
    }

    /// Zooms keeping what is under `at` where it is.
    fn zoom_around(&mut self, focus: Pos2, at: Pos2, by: f64) {
        let before = self.view.zoom;
        let after = (before + by).clamp(MIN_ZOOM, MAX_ZOOM);
        let pull = 1.0 / scale(before) - 1.0 / scale(after);
        let from = at - focus;
        self.view.zoom = after;
        self.view.centre.0 += f64::from(from.x) * pull;
        self.view.centre.1 = (self.view.centre.1 + f64::from(from.y) * pull).clamp(0.0, 1.0);
    }

    fn screen(&self, focus: Pos2, world: (f64, f64)) -> Pos2 {
        let scale = scale(self.view.zoom);
        pos2(
            focus.x + ((world.0 - self.view.centre.0) * scale) as f32,
            focus.y + ((world.1 - self.view.centre.1) * scale) as f32,
        )
    }

    /// The point of the world under a point of the screen.
    fn world(&self, focus: Pos2, at: Pos2) -> (f64, f64) {
        let scale = scale(self.view.zoom);
        (
            self.view.centre.0 + f64::from(at.x - focus.x) / scale,
            self.view.centre.1 + f64::from(at.y - focus.y) / scale,
        )
    }

    /// The tiles a view needs over `area`.
    fn needed(view: View, focus: Pos2, area: Rect) -> Vec<(i64, Tile)> {
        let z = view.zoom.round().clamp(0.0, MAX_ZOOM) as u8;
        let scale = scale(view.zoom);
        let world = |x: f32, y: f32| {
            (
                view.centre.0 + f64::from(x - focus.x) / scale,
                view.centre.1 + f64::from(y - focus.y) / scale,
            )
        };
        let (left, top) = world(area.left(), area.top());
        let (right, bottom) = world(area.right(), area.bottom());
        mercator::covering(z, left, top, right, bottom)
    }

    fn request(&mut self, time: f64, tiles: &[(i64, Tile)], ask: &mut dyn FnMut(Tile)) {
        for &(_, tile) in tiles {
            if self.waiting.len() >= ASKING {
                break;
            }
            let failed = self.failed.get(&tile).is_some_and(|at| time < at + RETRY);
            if !failed && !self.tiles.contains_key(&tile) && self.waiting.insert(tile) {
                ask(tile);
            }
        }
    }

    /// Draws the tiles, a shallower one stretched where one is not there yet.
    fn paint_tiles(
        &mut self,
        painter: &ui::Painter,
        focus: Pos2,
        tiles: &[(i64, Tile)],
        tint: Color32,
    ) {
        for &(column, (z, x, y)) in tiles {
            let side = f64::from(1_u32 << z);
            let corner = |c: f64, r: f64| {
                let at = self.screen(focus, (c / side, r / side));
                // Whole points: neighbouring tiles then meet without a seam.
                pos2(at.x.round(), at.y.round())
            };
            let rect = Rect::from_min_max(
                corner(column as f64, f64::from(y)),
                corner(column as f64 + 1.0, f64::from(y) + 1.0),
            );
            for up in 0..=z.min(5) {
                let parent = (z - up, x >> up, y >> up);
                let Some(kept) = self.tiles.get_mut(&parent) else {
                    continue;
                };
                kept.used = self.frame;
                let part = 1.0 / f32::from(1_u16 << up);
                let min = pos2(
                    (x - (parent.1 << up)) as f32 * part,
                    (y - (parent.2 << up)) as f32 * part,
                );
                let uv = Rect::from_min_size(min, vec2(part, part));
                painter.image(kept.texture.id(), rect, uv, tint);
                break;
            }
        }
    }

    /// Draws the map over `area` and asks for the tiles that are missing.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        area: Rect,
        scene: &Scene,
        ask: &mut dyn FnMut(Tile),
    ) -> Option<Asked> {
        self.frame += 1;
        let mut asked = None;
        let left = area.left() + scene.covered;
        let free = Rect::from_min_max(pos2(left, area.top()), area.max);
        let focus = free.center();
        self.seen = free.size();
        let response = ui.interact(area, Id::unique("map"), Sense::click_and_drag());
        response.widget_info(|| WidgetInfo::labeled(Role::Image, true, tr("Map")));
        let smooth = !look.system.reduced_motion;

        if response.drag_started() {
            self.flight = None;
            self.velocity = Vec2::ZERO;
        }
        if response.dragged() {
            self.shift(response.drag_delta());
        }
        if response.drag_stopped() && smooth {
            self.velocity = ui.input(|i| i.pointer.velocity());
        }
        if let Some(pointer) = response.hover_pos() {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            let by = f64::from(scroll) / 100.0 + f64::from(pinch.max(0.01).log2());
            if by != 0.0 {
                self.flight = None;
                self.velocity = Vec2::ZERO;
                self.zoom_around(focus, pointer, by);
            }
        }
        if response.double_clicked() {
            if let Some(at) = response.interact_pointer_pos() {
                let world = self.world(focus, at);
                // The point clicked comes half way to the middle, one level closer.
                let centre = (
                    (self.view.centre.0 + world.0) / 2.0,
                    (self.view.centre.1 + world.1) / 2.0,
                );
                self.fly(View {
                    centre,
                    zoom: (self.view.zoom + 1.0).min(MAX_ZOOM),
                });
            }
        }
        if response.secondary_clicked() || response.long_touched() {
            if let Some(at) = response.interact_pointer_pos() {
                let (x, y) = self.world(focus, at);
                let (latitude, longitude) = mercator::unproject(x, y);
                asked = Some(Asked::Point(latitude, longitude));
            }
        }
        self.advance(ui, response.dragged(), smooth);

        let painter = ui.painter().with_clip_rect(area);
        painter.rect_filled(area, 0.0, look.color(look.palette.surface_sunken));
        if self.on {
            let time = ui.input(|i| i.time);
            let visible = Self::needed(self.view, focus, area);
            // While flying, only where it lands is asked for.
            match &self.flight {
                Some(flight) => {
                    let landing = Self::needed(flight.to, focus, area);
                    self.request(time, &landing, ask);
                }
                None => self.request(time, &visible, ask),
            }
            let tint = if look.mode.is_dark() {
                Color32::from_gray(185)
            } else {
                Color32::WHITE
            };
            self.paint_tiles(&painter, focus, &visible, tint);
        }

        let accent = look.color(look.palette.accent_default);
        let points: Vec<Pos2> = scene
            .line
            .iter()
            .map(|&(latitude, longitude)| {
                self.screen(focus, mercator::project(latitude, longitude))
            })
            .fold(Vec::new(), |mut kept, at| {
                if kept
                    .last()
                    .is_none_or(|last: &Pos2| last.distance(at) >= 1.5)
                {
                    kept.push(at);
                }
                kept
            });
        if points.len() > 1 {
            painter.add(Shape::line(
                points.clone(),
                Stroke::new(9.0, Color32::WHITE),
            ));
            painter.add(Shape::line(points, Stroke::new(5.0, accent)));
        }
        let red = look.color(look.palette.status_danger_fg);
        for &(pin, latitude, longitude) in &scene.pins {
            let at = self.screen(focus, mercator::project(latitude, longitude));
            match pin {
                Pin::Place => {
                    let head = at - vec2(0.0, 24.0);
                    painter.add(Shape::convex_polygon(
                        vec![head + vec2(-9.0, 5.0), head + vec2(9.0, 5.0), at],
                        red,
                        Stroke::NONE,
                    ));
                    painter.circle_filled(head, 11.0, red);
                    painter.circle_filled(head, 4.0, Color32::WHITE);
                }
                Pin::Spot => {
                    painter.circle_filled(at, 16.0, accent.gamma_multiply(0.18));
                    painter.circle_filled(at, 9.0, Color32::WHITE);
                    painter.circle_filled(at, 6.5, accent);
                }
            }
        }
        if response.has_focus() {
            painter.rect_stroke(
                area,
                CornerRadius::same(12),
                focus_ring(look),
                ui::StrokeKind::Inside,
            );
        }
        // A frame of the window's colour outside a rounded edge rounds the map's corners.
        painter.rect_stroke(
            area,
            CornerRadius::same(12),
            Stroke::new(8.0, look.color(look.palette.surface_window)),
            ui::StrokeKind::Outside,
        );
        if let Some(credit) = self.credit(ui, look, area) {
            asked = Some(credit);
        }
        asked
    }

    /// OpenStreetMap is credited on the map itself.
    fn credit(&self, ui: &mut Ui, look: &Look, area: Rect) -> Option<Asked> {
        let text = nodalix_online::places::CREDIT;
        let galley = ui
            .painter()
            .layout_no_wrap(text.to_owned(), look.regular(10.5), look.quiet());
        let size = galley.size() + vec2(12.0, 6.0);
        let rect = Rect::from_min_size(area.right_bottom() - size - vec2(6.0, 6.0), size);
        let response = ui.interact(rect, Id::unique("map credit"), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Link, true, text));
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(6),
            look.color(look.palette.surface_panel).gamma_multiply(0.85),
        );
        ui.painter()
            .galley(rect.min + vec2(6.0, 3.0), galley, look.quiet());
        response.clicked().then_some(Asked::Credit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        let mut map = Map::new(true);
        let focus = pos2(500.0, 300.0);
        let at = pos2(700.0, 120.0);
        let before = map.world(focus, at);
        map.zoom_around(focus, at, 2.0);
        let after = map.world(focus, at);
        assert!((before.0 - after.0).abs() < 1e-9 && (before.1 - after.1).abs() < 1e-9);
        assert!((map.centre().2 - 7.5).abs() < 1e-9);
    }

    #[test]
    fn a_tile_that_failed_is_not_asked_again_at_once() {
        let mut map = Map::new(true);
        let ctx = ui::Context::default();
        let mut asked = Vec::new();
        let tiles = [(0, (1, 0, 0)), (1, (1, 1, 0))];
        map.request(0.0, &tiles, &mut |t| asked.push(t));
        map.request(0.0, &tiles, &mut |t| asked.push(t));
        assert_eq!(asked.len(), 2);
        map.receive(&ctx, (1, 0, 0), None);
        map.request(1.0, &tiles, &mut |t| asked.push(t));
        assert_eq!(asked.len(), 2);
        map.request(RETRY + 1.0, &tiles, &mut |t| asked.push(t));
        assert_eq!(asked.len(), 3);
    }
}
