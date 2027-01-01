// SPDX-License-Identifier: GPL-3.0-or-later
//! What goes on a screen, whichever way the engine is running.

mod corners;
use corners::Rounded;
use std::{
    cell::RefCell,
    time::{Duration, Instant},
};

use nodalia_theme::{Accent, Mode, Rgba, motion};

use smithay::{
    backend::renderer::{
        element::{
            AsRenderElements, Element, Id, Kind,
            memory::{MemoryRenderBuffer, MemoryRenderBufferRenderElement},
            solid::SolidColorRenderElement,
            surface::{WaylandSurfaceRenderElement, render_elements_from_surface_tree},
            texture::TextureRenderElement,
            utils::{CropRenderElement, Relocate, RelocateRenderElement, RescaleRenderElement},
        },
        gles::{GlesRenderer, GlesTexture},
        utils::CommitCounter,
    },
    desktop::{Window, layer_map_for_output, utils::send_frames_surface_tree},
    input::pointer::{CursorImageStatus, CursorImageSurfaceData},
    output::Output,
    utils::{Logical, Point, Rectangle, Scale},
    wayland::{compositor, shell::wlr_layer::Layer},
};

use crate::{
    State, anim, anim::Look, cursor::Cursors, dock, geometry::Backdrop, launcher, overview::Area,
    wallpaper, windows::memory,
};

/// The colour behind everything, until there is a wallpaper.
pub const BACKGROUND: [f32; 4] = [0.075, 0.08, 0.1, 1.0];

smithay::backend::renderer::element::render_elements! {
    pub Frame<=GlesRenderer>;
    Surface=WaylandSurfaceRenderElement<GlesRenderer>,
    Round=Rounded<WaylandSurfaceRenderElement<GlesRenderer>>,
    RoundMoving=Rounded<RelocateRenderElement<RescaleRenderElement<WaylandSurfaceRenderElement<GlesRenderer>>>>,
    Moving=RelocateRenderElement<RescaleRenderElement<WaylandSurfaceRenderElement<GlesRenderer>>>,
    Cropped=CropRenderElement<RelocateRenderElement<RescaleRenderElement<WaylandSurfaceRenderElement<GlesRenderer>>>>,
    Picture=MemoryRenderBufferRenderElement<GlesRenderer>,
    Window=CropRenderElement<MemoryRenderBufferRenderElement<GlesRenderer>>,
    Solid=SolidColorRenderElement,
    Ghost=TextureRenderElement<GlesTexture>,
    Glass=CropRenderElement<TextureRenderElement<GlesTexture>>,
}

/// The rectangles the engine draws itself, each with a name of its own.
pub mod paint {
    pub const SELECTED: usize = 0;
    pub const ACTIVE: usize = 1;
    pub const ONTO: usize = 2;
    /// Where a dragged window would go.
    pub const PREVIEW: usize = 3;
    /// Dims what is behind the overview.
    pub const SCRIM: usize = 4;
    /// Stands in for the blurred wallpaper where there is none.
    pub const COVER: usize = 5;
    /// Four edges around the landing area of a dragged window.
    pub const OUTLINE: usize = 6;
    /// The first of as many as there are workspaces.
    pub const SPACES: usize = OUTLINE + 4;
}

/// Keep startup callbacks until we know the surface geometry. After that,
/// a window spanning two monitors can receive a frame on either one.
fn intersects_output(
    area: Option<Rectangle<i32, Logical>>,
    bounds: Option<Rectangle<i32, Logical>>,
) -> bool {
    match (area, bounds) {
        (Some(screen), Some(window)) => window.is_empty() || window.overlaps(screen),
        _ => true,
    }
}

fn coverage(alpha: f32, done: f32) -> (f32, f32) {
    let front = alpha * done.clamp(0.0, 1.0);
    let back = (alpha - front) / (1.0 - front).max(f32::EPSILON);
    (front, back)
}

/// How tall the letters of a name are.
const NAME_HEIGHT: f64 = 13.0;
/// The height of a chip with a name, and the room at its ends.
const CHIP: f64 = 26.0;
const CHIP_SIDE: f64 = 12.0;

/// When an application view first had something to show.
struct Appeared(Option<Instant>);

/// Where the point of a cursor drawn by a program sits inside its picture.
fn hotspot(cursor: &CursorImageStatus) -> Point<i32, Logical> {
    let CursorImageStatus::Surface(surface) = cursor else {
        return Point::default();
    };
    compositor::with_states(surface, |states| {
        states
            .data_map
            .get::<CursorImageSurfaceData>()
            .and_then(|data| data.lock().ok().map(|data| data.hotspot))
            .unwrap_or_default()
    })
}

impl State {
    /// A rectangle of one colour. `name` tells it apart from the others drawn.
    pub fn solid(
        &self,
        output: &Output,
        name: usize,
        area: Area,
        color: Rgba,
        alpha: f64,
    ) -> Frame {
        let mut names = self.paint.borrow_mut();
        if names.len() <= name {
            names.resize_with(name + 1, Id::new);
        }
        let scale = output.current_scale().fractional_scale();
        let origin = self
            .space
            .output_geometry(output)
            .map_or_else(Point::default, |g| g.loc)
            .to_f64();
        let place = Rectangle::new(area.loc - origin, area.size).to_physical_precise_round(scale);
        let part = |value: u8| f32::from(value) / 255.0;
        let alpha = alpha as f32 * part(color.a);
        // Colours go to the renderer already multiplied by how solid they are.
        let color = [
            part(color.r) * alpha,
            part(color.g) * alpha,
            part(color.b) * alpha,
            alpha,
        ];
        Frame::Solid(SolidColorRenderElement::new(
            names[name].clone(),
            place,
            CommitCounter::default(),
            color,
            Kind::Unspecified,
        ))
    }

    /// A round card over `area`, which is in the space of all the screens.
    pub fn card_picture(
        &self,
        renderer: &mut GlesRenderer,
        output: &Output,
        area: Area,
        radius: f64,
        color: Rgba,
        alpha: f64,
    ) -> Option<Frame> {
        let scale = output.current_scale().fractional_scale();
        let pixels = |length: f64| (length * scale).round() as i32;
        let size = (pixels(area.size.w), pixels(area.size.h));
        let (buffer, size) = self.pictures.card(size, pixels(radius), color)?;
        self.picture(renderer, output, area.loc, &buffer, size, alpha)
    }

    /// `text` on a dark chip as wide as it needs, up to `room`, with the middle of its lower
    /// edge at `at`. Front first.
    pub fn chip(
        &self,
        renderer: &mut GlesRenderer,
        output: &Output,
        text: &str,
        at: Point<f64, Logical>,
        room: f64,
        alpha: f64,
    ) -> Vec<Frame> {
        let scale = output.current_scale().fractional_scale();
        let pixels = |length: f64| (length * scale).round() as i32;
        let palette = Mode::Dark.palette_with(Accent::Nodalix);
        let Some((_, size)) = self.pictures.name(
            text,
            pixels(NAME_HEIGHT),
            pixels(room - CHIP_SIDE * 2.0),
            palette.text_primary,
        ) else {
            return Vec::new();
        };
        let width = f64::from(size.0) / scale + CHIP_SIDE * 2.0;
        let area = Area::new(
            (at.x - width / 2.0, at.y - CHIP).into(),
            (width, CHIP).into(),
        );
        let mut back = palette.surface_panel;
        back.a = 235;
        // Centre the measured line with the original layout width so that
        // drawing uses the same cache entry and the same truncation.
        let line = room - CHIP_SIDE * 2.0;
        let label = Area::new((at.x - line / 2., area.loc.y).into(), (line, CHIP).into());
        [
            self.name_picture(renderer, output, text, label, palette.text_primary, alpha),
            self.card_picture(renderer, output, area, CHIP / 2.0, back, alpha),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    /// `text` on one line, centred in `area`.
    pub fn name_picture(
        &self,
        renderer: &mut GlesRenderer,
        output: &Output,
        text: &str,
        area: Area,
        color: Rgba,
        alpha: f64,
    ) -> Option<Frame> {
        let scale = output.current_scale().fractional_scale();
        let pixels = |length: f64| (length * scale).round() as i32;
        let (buffer, size) =
            self.pictures
                .name(text, pixels(NAME_HEIGHT), pixels(area.size.w), color)?;
        let at = Point::from((
            area.loc.x + (area.size.w - f64::from(size.0) / scale) / 2.0,
            area.loc.y + (area.size.h - f64::from(size.1) / scale) / 2.0,
        ));
        self.picture(renderer, output, at, &buffer, size, alpha)
    }

    /// A picture the engine drew, pixel for pixel, with its corner at `at`.
    fn picture(
        &self,
        renderer: &mut GlesRenderer,
        output: &Output,
        at: Point<f64, Logical>,
        buffer: &MemoryRenderBuffer,
        size: (i32, i32),
        alpha: f64,
    ) -> Option<Frame> {
        let scale = output.current_scale().fractional_scale();
        let origin = self
            .space
            .output_geometry(output)
            .map_or_else(Point::default, |g| g.loc)
            .to_f64();
        let corner: Point<i32, _> = (at - origin).to_physical_precise_round(scale);
        let shown = |length: i32| (f64::from(length) / scale).round() as i32;
        MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            corner.to_f64(),
            buffer,
            Some(alpha as f32),
            Some(Rectangle::from_size(
                (f64::from(size.0), f64::from(size.1)).into(),
            )),
            Some((shown(size.0), shown(size.1)).into()),
            Kind::Unspecified,
        )
        .ok()
        .map(Frame::Picture)
    }

    /// The pointer a program draws for itself, at `at` on the screen.
    pub fn program_cursor(
        &self,
        renderer: &mut GlesRenderer,
        at: Point<f64, Logical>,
        scale: f64,
    ) -> Vec<Frame> {
        let CursorImageStatus::Surface(surface) = &self.cursor else {
            return Vec::new();
        };
        let at = (at - hotspot(&self.cursor).to_f64())
            .to_physical(scale)
            .to_i32_round();
        render_elements_from_surface_tree::<_, WaylandSurfaceRenderElement<GlesRenderer>>(
            renderer,
            surface,
            at,
            scale,
            1.0,
            Kind::Cursor,
        )
        .into_iter()
        .map(Frame::Surface)
        .collect()
    }

    /// A window, moved and faded as it is on this frame.
    fn window_elements(
        &self,
        renderer: &mut GlesRenderer,
        window: &Window,
        output: &Output,
    ) -> Vec<Frame> {
        let scale = output.current_scale().fractional_scale();
        let area = self.space.output_geometry(output).unwrap_or_default();
        let at = self.space.element_location(window).unwrap_or_default() - area.loc;
        let look = self.animations.frame.window(None);
        let geometry = window.geometry();
        let now = Rectangle::new(at + area.loc, geometry.size);
        let pose = self.visible_pose(window, now);
        let drawn = pose.rect;
        if look == Look::STILL
            && !area.overlaps(drawn)
            && !area.overlaps(pose.bounds(geometry, window.bbox_with_popups()))
        {
            return Vec::new();
        }
        let surfaces = window.render_elements::<WaylandSurfaceRenderElement<GlesRenderer>>(
            renderer,
            (at - geometry.loc).to_physical_precise_round(scale),
            scale.into(),
            look.opacity * pose.opacity,
        );
        let round = memory(window, |m| {
            !m.fullscreen && !m.installer && m.snap != Some(crate::geometry::Snap::Maximized)
        });
        let body = Rectangle::new(at, now.size).to_physical_precise_round(scale);
        // Keep popups and small subsurfaces (menus, tooltips) independent.
        let covers = |surface: &WaylandSurfaceRenderElement<GlesRenderer>| {
            round && surface.geometry(scale.into()).contains_rect(body)
        };
        let radius = (14.0 * scale).round() as i32;
        if (drawn == now && look == Look::STILL) || now.size.is_empty() {
            return surfaces
                .into_iter()
                .map(|item| {
                    if !covers(&item) {
                        return Frame::Surface(item);
                    }
                    let bounds = item.geometry(scale.into());
                    Frame::Round(Rounded::new(item, body, bounds, radius))
                })
                .collect();
        }
        // One transform covers opening, snapping and an incoming workspace.
        let corner = at.to_physical_precise_round(scale);
        let scaled = Scale {
            x: f64::from(drawn.size.w) / f64::from(now.size.w),
            y: f64::from(drawn.size.h) / f64::from(now.size.h),
        };
        let mut moved: Point<i32, _> = (drawn.loc - now.loc).to_physical_precise_round(scale);
        moved.x += (look.shift * f64::from(area.size.w) * scale).round() as i32;
        surfaces
            .into_iter()
            .map(|surface| {
                let clip = covers(&surface);
                let sized = RescaleRenderElement::from_element(surface, corner, scaled);
                let item = RelocateRenderElement::from_element(sized, moved, Relocate::Relative);
                if !clip {
                    return Frame::Moving(item);
                }
                let rect = Rectangle::new(
                    body.loc + moved,
                    drawn.size.to_physical_precise_round(scale),
                );
                let bounds = item.geometry(scale.into());
                Frame::RoundMoving(Rounded::new(item, rect, bounds, radius))
            })
            .collect()
    }

    /// Shell layers are assembled from the back so the blur only sees what is
    /// underneath. Each returned list is still in Smithay front-to-back order.
    fn layer_elements(
        &self,
        renderer: &mut GlesRenderer,
        output: &Output,
        layer: Layer,
        below: &[Frame],
    ) -> Vec<Frame> {
        let scale = output.current_scale().fractional_scale();
        let screen = self.space.output_geometry(output).unwrap_or_default().size;
        // The dock also borrows the layer map. Read its animation before the loop.
        let (dock_drop, dock_gone) = self.dock_drop(output);
        let map = layer_map_for_output(output);
        let mut elements = Vec::new();
        for surface in map.layers_on(layer).rev() {
            let Some(mut place) = map.layer_geometry(surface) else {
                continue;
            };
            let name = surface.namespace();
            if name == dock::NAMESPACE {
                if dock_gone {
                    continue;
                }
                place.loc.y += dock_drop;
            }
            let since = surface
                .user_data()
                .get::<RefCell<Appeared>>()
                .and_then(|appeared| appeared.borrow().0);
            let card = launcher::CARDS.contains(&name) || name == "polkit";
            let (opacity, offset) = if card || name == "osd" {
                let (opacity, offset) = anim::sheet(since, self.animations.frame.at, name == "osd");
                place.loc.y += offset;
                (opacity, offset)
            } else {
                (self.animations.frame.view_opacity(since), 0)
            };
            let surfaces = surface.render_elements::<WaylandSurfaceRenderElement<GlesRenderer>>(
                renderer,
                place.loc.to_physical_precise_round(scale),
                scale.into(),
                opacity,
            );
            if surfaces.is_empty() {
                continue;
            }
            elements.extend(surfaces.into_iter().map(Frame::Surface));
            if name == dock::BAR {
                let at = place.loc.to_f64().to_physical(scale);
                let mut draw = |picture: &wallpaper::Wallpaper, alpha: f32| {
                    let band = MemoryRenderBufferRenderElement::from_buffer(
                        renderer,
                        at,
                        &picture.panel,
                        Some(alpha * opacity),
                        None,
                        Some(place.size),
                        Kind::Unspecified,
                    );
                    elements.extend(band.ok().map(Frame::Picture));
                };
                if let Some(current) = &self.wallpaper {
                    let old = self.fading_wallpaper();
                    draw(current, old.map_or(1.0, |(_, t)| t));
                    if let Some((old, _)) = old {
                        draw(old, 1.0);
                    }
                }
                continue;
            }
            let (body, radius, live) = if name == dock::NAMESPACE {
                (
                    dock::places(surface, place).0,
                    dock::RADIUS,
                    self.dock_covered(output),
                )
            } else if name == "widgets" {
                for tile in dock::widget_bodies(surface, place) {
                    if let Some(region) = Backdrop::new(tile, screen, 20) {
                        elements.extend(self.rounded_wallpaper(renderer, output, region, opacity));
                    }
                }
                continue;
            } else if card {
                let body = dock::places(surface, place).0;
                // An older shell has no body hint. Never obscure the entire desktop.
                if body == place {
                    continue;
                }
                (body, 20, true)
            } else if name == "osd" {
                (place, place.size.h / 2, true)
            } else {
                continue;
            };
            let (offset, travel) = if name == dock::NAMESPACE {
                (dock_drop, screen.h - (body.loc.y - dock_drop))
            } else {
                (offset, anim::sheet_offset(name == "osd"))
            };
            let Some(region) = Backdrop::sliding(body, screen, radius, offset, travel) else {
                continue;
            };
            if live
                && !below.is_empty()
                && let Some(glass) = self
                    .frost
                    .draw(renderer, surface, region, scale, below, opacity)
            {
                elements.extend(glass);
            } else {
                elements.extend(self.rounded_wallpaper(renderer, output, region, opacity));
            }
        }
        elements
    }

    /// Draw the picker above the moving client. The outline stays visible
    /// even if the client entirely covers the proposed landing area.
    fn preview_elements(&self, renderer: &mut GlesRenderer, output: &Output) -> Vec<Frame> {
        let Some(preview) = &self.preview else {
            return Vec::new();
        };
        let now = self.animations.frame.at;
        let progress = preview
            .since
            .and_then(|since| anim::progress(since, now, motion::STATE))
            .unwrap_or(1.0);
        let accent = Mode::Dark.palette_with(Accent::Nodalix).accent_default;
        let area = preview.hint.at(now).to_f64();
        let shown = preview.opacity_at(progress);
        let picker = self.mosaic.picker.guide.as_ref();
        let mut frames = Vec::new();
        if let Some(guide) = picker.filter(|g| g.usable == self.usable_area(output)) {
            guide.paint(now, accent, |area, radius, color, alpha, name| {
                let area = crate::windows::rectangle(area).to_f64();
                frames.extend(match name {
                    Some(text) => self.name_picture(renderer, output, text, area, color, alpha),
                    None => {
                        self.card_picture(renderer, output, area, f64::from(radius), color, alpha)
                    }
                });
            });
        }
        if shown > 0.0
            && self
                .space
                .output_geometry(output)
                .is_some_and(|s| s.overlaps(preview.hint.target))
        {
            let (x, y) = (area.loc.x, area.loc.y);
            let (w, h) = (area.size.w, area.size.h);
            // Solid strips keep the cache independent of window size. A full
            // screen bitmap for every intermediate size would be expensive.
            if w > 4.0 && h > 4.0 {
                let lines = [
                    (x, y, w, 2.0),
                    (x, y + h - 2.0, w, 2.0),
                    (x, y + 2.0, 2.0, h - 4.0),
                    (x + w - 2.0, y + 2.0, 2.0, h - 4.0),
                ];
                for (i, (x, y, w, h)) in lines.into_iter().enumerate() {
                    let line = Area::new((x, y).into(), (w, h).into());
                    frames.push(self.solid(output, paint::OUTLINE + i, line, accent, shown * 0.88));
                }
            }
            frames.push(self.solid(output, paint::PREVIEW, area, accent, shown * 0.14));
        }
        frames
    }

    pub(crate) fn wallpaper_visible_on(&self, output: &Output) -> bool {
        !self.lock.locked && (self.overview_open() || self.fullscreen_on(output).is_none())
    }

    /// The DRM backend is temporarily taken out of State while drawing.
    /// Use the outputs actually active in that session, not a second lookup.
    pub(crate) fn update_video_visibility<'a>(&self, mut active: impl Iterator<Item = &'a Output>) {
        let visible = active.any(|output| self.wallpaper_visible_on(output));
        self.wallpaper_source
            .paused
            .store(!visible, std::sync::atomic::Ordering::Relaxed);
    }

    /// Sample once before drawing any monitor. This is also the time of
    /// any captures made while presenting these frames.
    pub fn prepare_scene(&mut self) {
        let wallpaper = self.previous_wallpaper.as_ref().map(|(_, since)| *since);
        self.animations.sample(Instant::now(), wallpaper);
        if !self.overview_open() {
            self.animations.frame = self.animations.frame.for_desktop();
        }
        self.refresh_edge();
        self.update_ghosts();
        self.prepare_overview();
        if self.lock.locked || self.animations.frame.wallpaper.is_none() {
            self.previous_wallpaper = None;
        }
    }

    fn fading_wallpaper(&self) -> Option<(&wallpaper::Wallpaper, f32)> {
        let (old, _) = self.previous_wallpaper.as_ref()?;
        Some((old, self.animations.frame.wallpaper?))
    }

    /// Start the clock only after a view has a buffer to show.
    pub fn view_shown(&mut self, output: &Output) {
        let map = layer_map_for_output(output);
        for layer in map.layers().filter(|l| {
            matches!(
                l.namespace(),
                launcher::NAMESPACE
                    | launcher::QUICK
                    | launcher::CLOCK
                    | launcher::SEARCH
                    | "polkit"
                    | "osd"
            )
        }) {
            if layer.bbox().size.is_empty() {
                continue;
            }
            let transition = if layer.namespace() == launcher::NAMESPACE {
                motion::STATE
            } else {
                motion::ENTER
            };
            layer
                .user_data()
                .insert_if_missing(|| RefCell::new(Appeared(self.animations.begin(transition))));
        }
    }

    /// The pointer, if it is on a screen.
    pub fn pointer_elements(
        &self,
        renderer: &mut GlesRenderer,
        cursors: &mut Cursors,
        output: &Output,
    ) -> Vec<Frame> {
        let (Some(pointer), Some(area)) =
            (self.seat.get_pointer(), self.space.output_geometry(output))
        else {
            return Vec::new();
        };
        let at = pointer.current_location();
        if !area.to_f64().contains(at) {
            return Vec::new();
        }
        let at = at - area.loc.to_f64();
        let scale = output.current_scale().fractional_scale();
        let CursorImageStatus::Named(icon) = &self.cursor else {
            return self.program_cursor(renderer, at, scale);
        };
        let picture = cursors.picture(*icon, scale.ceil() as u32);
        MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            (at - picture.hotspot).to_physical(scale),
            &picture.buffer,
            None,
            None,
            None,
            Kind::Cursor,
        )
        .map_err(|error| tracing::warn!(%error, "could not draw the pointer"))
        .ok()
        .map(Frame::Picture)
        .into_iter()
        .collect()
    }

    /// Everything on a screen but the pointer, from the front to the back.
    pub fn screen_elements(&self, renderer: &mut GlesRenderer, output: &Output) -> Vec<Frame> {
        if self.lock.locked {
            // The lock lets the blurred wallpaper through; nothing else is ever behind it.
            let mut elements = self.lock_elements(renderer, output);
            elements.extend(self.wallpaper_element(renderer, output, None, true, 1.0));
            return elements;
        }
        let mut desktop = self.switcher_elements(renderer, output);
        if !self.switcher_open() && !self.overview_open() && self.launcher_opacity(output).is_none()
        {
            desktop.extend(self.edge_preview_elements(renderer, output));
            desktop.extend(self.workspace_indicator_elements(renderer, output));
        }
        desktop.extend(self.desktop_elements(renderer, output));
        let mut elements = self.layer_elements(renderer, output, Layer::Overlay, &desktop);
        elements.extend(desktop);
        elements
    }

    fn desktop_elements(&self, renderer: &mut GlesRenderer, output: &Output) -> Vec<Frame> {
        let mut scene = if let Some(overview) = self.overview_elements(renderer, output) {
            overview
        } else if let Some(window) = self.fullscreen_on(output)
            && memory(&window, |m| m.morph).is_none()
            && self.animations.frame.departing.is_none()
        {
            // Only overlays remain above a settled fullscreen window.
            return self.window_elements(renderer, &window, output);
        } else {
            let mut windows = self.preview_elements(renderer, output);
            if let Some(shown) = self.launcher_opacity(output) {
                windows.extend(self.blurred(renderer, output, shown));
            }
            let area = self.space.output_geometry(output).unwrap_or_default();
            // The transferred surface travels from the actual release point
            // to its tile independently of the two sliding desktop planes.
            let flying = self.edge_flight();
            if let Some((window, to)) = flying
                && area.overlaps(to)
                && let Some(real) = self.space.element_geometry(window)
            {
                windows.extend(
                    self.placed(renderer, output, window, real.to_f64(), to.to_f64(), 1.)
                        .into_iter()
                        .map(Frame::Moving),
                );
            }
            let live_start = windows.len();
            windows.extend(self.ghost_elements(output));
            for window in self.space.elements().rev() {
                // Input already belongs to the destination. Until arrival,
                // the image can still be on the previous monitor.
                if self
                    .space
                    .element_bbox(window)
                    .is_some_and(|bbox| bbox.overlaps(area))
                    || memory(window, |m| m.morph.is_some())
                {
                    if flying.is_some_and(|(carried, _)| carried == window) {
                        continue;
                    }
                    windows.extend(self.window_elements(renderer, window, output));
                }
            }
            // Reuse parked surfaces for the outgoing half, without another screen texture.
            if let Some((key, look)) = self.animations.frame.departing {
                let parked_start = windows.len();
                for (window, at) in self.workspaces.by_key(key).iter().rev() {
                    let real = Rectangle::new(*at, window.geometry().size);
                    if !area.overlaps(real) {
                        continue;
                    }
                    let mut to = real.to_f64();
                    to.loc.x += look.shift * f64::from(area.size.w);
                    let alpha = f64::from(look.opacity);
                    windows.extend(
                        self.placed(renderer, output, window, real.to_f64(), to, alpha)
                            .into_iter()
                            .map(Frame::Moving),
                    );
                }
                // Keep the destination in front across release, even while
                // its surfaces still belong to a parked workspace.
                if self.animations.frame.parked_in_front() {
                    windows[live_start..].rotate_left(parked_start - live_start);
                }
            }
            windows
        };
        scene.extend(self.layer_elements(renderer, output, Layer::Bottom, &[]));
        scene.extend(self.layer_elements(renderer, output, Layer::Background, &[]));
        scene.extend(self.wallpaper_layers(renderer, output, None, false, 1.0));
        let mut top = self.layer_elements(renderer, output, Layer::Top, &scene);
        top.extend(scene);
        top
    }

    /// Front to back. Preserve the requested coverage even on translucent blur strips.
    fn wallpaper_layers(
        &self,
        renderer: &mut GlesRenderer,
        output: &Output,
        region: Option<Rectangle<i32, Logical>>,
        soft: bool,
        alpha: f32,
    ) -> impl Iterator<Item = Frame> + use<> {
        let old = self.fading_wallpaper();
        let (front, back) = coverage(alpha, old.map_or(1.0, |(_, done)| done));
        let current = self.wallpaper_element(renderer, output, region, soft, front);
        let previous = old.and_then(|(old, _)| {
            let picture = if soft { &old.soft } else { &old.sharp };
            self.wallpaper_picture(renderer, output, region, picture, back)
        });
        [current, previous].into_iter().flatten()
    }

    /// The wallpaper, or its blurred copy, behind a region of a screen or behind all of it.
    fn wallpaper_element(
        &self,
        renderer: &mut GlesRenderer,
        output: &Output,
        region: Option<Rectangle<i32, Logical>>,
        soft: bool,
        alpha: f32,
    ) -> Option<Frame> {
        let wallpaper = self.wallpaper.as_ref()?;
        let picture = if soft {
            &wallpaper.soft
        } else {
            &wallpaper.sharp
        };
        self.wallpaper_picture(renderer, output, region, picture, alpha)
    }

    fn wallpaper_picture(
        &self,
        renderer: &mut GlesRenderer,
        output: &Output,
        region: Option<Rectangle<i32, Logical>>,
        picture: &wallpaper::Picture,
        alpha: f32,
    ) -> Option<Frame> {
        let screen = self.space.output_geometry(output)?.size;
        let region = region.unwrap_or_else(|| Rectangle::from_size(screen));
        let part = wallpaper::behind(wallpaper::cover(picture.size, screen), screen, region);
        let scale = output.current_scale().fractional_scale();
        MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            region.loc.to_f64().to_physical(scale),
            &picture.buffer,
            Some(alpha),
            Some(part),
            Some(region.size),
            Kind::Unspecified,
        )
        .ok()
        .map(Frame::Picture)
    }

    /// The whole wallpaper, small, in a region of a screen.
    pub fn small_wallpaper(
        &self,
        renderer: &mut GlesRenderer,
        output: &Output,
        region: Rectangle<i32, Logical>,
        alpha: f32,
    ) -> Option<Frame> {
        let picture = &self.wallpaper.as_ref()?.sharp;
        let screen = self.space.output_geometry(output)?.size;
        let scale = output.current_scale().fractional_scale();
        MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            region.loc.to_f64().to_physical(scale),
            &picture.buffer,
            Some(alpha),
            Some(wallpaper::cover(picture.size, screen)),
            Some(region.size),
            Kind::Unspecified,
        )
        .ok()
        .map(Frame::Picture)
    }

    /// The blurred wallpaper over a whole screen, or the plain colour without one.
    pub fn blurred(&self, renderer: &mut GlesRenderer, output: &Output, alpha: f32) -> Vec<Frame> {
        let layers: Vec<_> = self
            .wallpaper_layers(renderer, output, None, true, alpha)
            .collect();
        if !layers.is_empty() {
            return layers;
        }
        let area = self
            .space
            .output_geometry(output)
            .unwrap_or_default()
            .to_f64();
        let part = |value: f32| (value * 255.0).round() as u8;
        let [r, g, b, _] = BACKGROUND;
        let color = Rgba {
            r: part(r),
            g: part(g),
            b: part(b),
            a: 255,
        };
        vec![self.solid(output, paint::COVER, area, color, f64::from(alpha))]
    }

    /// The blurred wallpaper in a region with round corners: one picture of the whole region,
    /// seen through upright strips.
    fn rounded_wallpaper(
        &self,
        renderer: &mut GlesRenderer,
        output: &Output,
        region: Backdrop,
        opacity: f32,
    ) -> Vec<Frame> {
        let scale = output.current_scale().fractional_scale();
        let body = region.body;
        dock::rounded(body, region.radius)
            .into_iter()
            .flat_map(|strip| {
                let strip = strip.to_physical_precise_round(scale);
                self.wallpaper_layers(renderer, output, Some(body), true, opacity)
                    .filter_map(move |element| {
                        let Frame::Picture(whole) = element else {
                            return None;
                        };
                        CropRenderElement::from_element(whole, scale, strip).map(Frame::Window)
                    })
            })
            .collect()
    }

    /// How much of the application view is showing on a screen, if it is open there.
    fn launcher_opacity(&self, output: &Output) -> Option<f32> {
        let map = layer_map_for_output(output);
        let view = map
            .layers()
            .find(|layer| layer.namespace() == launcher::NAMESPACE)?;
        let since = view.user_data().get::<RefCell<Appeared>>()?.borrow().0;
        Some(self.animations.frame.view_opacity(since))
    }

    /// Tells the programs on a screen they may draw their next picture.
    pub fn send_frames(&self, output: &Output) {
        let time = self.started.elapsed();
        if let Some(surface) = self.lock_surfaces_of(output) {
            send_frames_surface_tree(&surface, output, time, Some(Duration::ZERO), |_, _| {
                Some(output.clone())
            });
        }
        if !self.lock.locked {
            // A second monitor (or its wallpaper) must not drive clients that
            // only appear on the first one. Keep callbacks for windows that
            // span outputs, and while overview or workspace transitions run.
            let restrict = !self.overview_open() && self.animations.frame.departing.is_none();
            let area = self.space.output_geometry(output);
            let fullscreen = self
                .fullscreen_on(output)
                .filter(|window| restrict && memory(window, |m| m.morph).is_none());
            for window in self.space.elements() {
                if fullscreen.as_ref().is_some_and(|top| top != window)
                    || (restrict && !intersects_output(area, self.space.element_bbox(window)))
                {
                    continue;
                }
                window.send_frame(output, time, Some(Duration::ZERO), |_, _| {
                    Some(output.clone())
                });
            }
            for layer in layer_map_for_output(output).layers() {
                layer.send_frame(output, time, Some(Duration::ZERO), |_, _| {
                    Some(output.clone())
                });
            }
        }
        if let CursorImageStatus::Surface(surface) = &self.cursor {
            send_frames_surface_tree(surface, output, time, Some(Duration::ZERO), |_, _| {
                Some(output.clone())
            });
        }
    }
}

#[cfg(test)]
mod wallpaper_tests {
    #[test]
    fn frame_callbacks_follow_the_output_without_starving_new_windows() {
        use super::{Rectangle, intersects_output};
        let screen = Some(Rectangle::new((0, 0).into(), (1920, 1080).into()));
        let window = |x| Some(Rectangle::new((x, 0).into(), (640, 480).into()));
        assert!(intersects_output(screen, None));
        assert!(intersects_output(screen, Some(Rectangle::default())));
        assert!(intersects_output(screen, window(-100)));
        assert!(intersects_output(screen, window(1600)));
        assert!(!intersects_output(screen, window(-1000)));
        assert!(!intersects_output(screen, window(2000)));
    }

    #[test]
    fn transitions_preserve_the_opacity_of_each_blur_strip() {
        for alpha in [0.0, 0.1, 0.56, 1.0] {
            for step in 0..=100 {
                let (front, back) = super::coverage(alpha, step as f32 / 100.0);
                assert!((front + back * (1.0 - front) - alpha).abs() < 0.00001);
                assert!((0.0..=1.0).contains(&back));
            }
        }
    }
}
