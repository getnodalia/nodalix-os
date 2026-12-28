// SPDX-License-Identifier: GPL-3.0-or-later
//! What goes on a screen, whichever way the engine is running.

use std::{
    cell::RefCell,
    time::{Duration, Instant},
};

use nodalia_theme::{Accent, Mode, Rgba, motion};

use smithay::{
    backend::renderer::{
        element::{
            AsRenderElements, Id, Kind,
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
    State, anim,
    anim::{Animations, Look},
    cursor::Cursors,
    dock,
    geometry::Backdrop,
    launcher,
    overview::Area,
    wallpaper,
    windows::memory,
};

/// The colour behind everything, until there is a wallpaper.
pub const BACKGROUND: [f32; 4] = [0.075, 0.08, 0.1, 1.0];

smithay::backend::renderer::element::render_elements! {
    pub Frame<=GlesRenderer>;
    Surface=WaylandSurfaceRenderElement<GlesRenderer>,
    Moving=RelocateRenderElement<RescaleRenderElement<WaylandSurfaceRenderElement<GlesRenderer>>>,
    Cropped=CropRenderElement<RelocateRenderElement<RescaleRenderElement<WaylandSurfaceRenderElement<GlesRenderer>>>>,
    Picture=MemoryRenderBufferRenderElement<GlesRenderer>,
    Window=CropRenderElement<MemoryRenderBufferRenderElement<GlesRenderer>>,
    Solid=SolidColorRenderElement,
    Ghost=RescaleRenderElement<TextureRenderElement<GlesTexture>>,
    Glass=CropRenderElement<TextureRenderElement<GlesTexture>>,
}

/// The rectangles the engine draws itself, each with a name of its own.
pub mod paint {
    pub const SELECTED: usize = 0;
    pub const ACTIVE: usize = 1;
    pub const ONTO: usize = 2;
    /// The first of five: where a dragged window would go.
    pub const PREVIEW: usize = 3;
    /// Dims what is behind the overview.
    pub const SCRIM: usize = 8;
    /// Stands in for the blurred wallpaper where there is none.
    pub const COVER: usize = 9;
    /// The first of as many as there are workspaces.
    pub const SPACES: usize = 10;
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
        [
            self.name_picture(renderer, output, text, area, palette.text_primary, alpha),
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
        let look = self.animations.window(memory(window, |m| m.appeared));
        let now = Rectangle::new(at + area.loc, window.geometry().size);
        let drawn = self.drawn(window, now);
        let surfaces = window.render_elements::<WaylandSurfaceRenderElement<GlesRenderer>>(
            renderer,
            (at - window.geometry().loc).to_physical_precise_round(scale),
            scale.into(),
            look.opacity,
        );
        if drawn != now && now.size.w > 0 && now.size.h > 0 {
            // Its picture is stretched into where it is on its way.
            let corner = at.to_physical_precise_round(scale);
            let scaled = Scale {
                x: f64::from(drawn.size.w) / f64::from(now.size.w),
                y: f64::from(drawn.size.h) / f64::from(now.size.h),
            };
            let moved: Point<i32, _> = (drawn.loc - now.loc).to_physical_precise_round(scale);
            return surfaces
                .into_iter()
                .map(|surface| {
                    let sized = RescaleRenderElement::from_element(surface, corner, scaled);
                    Frame::Moving(RelocateRenderElement::from_element(
                        sized,
                        moved,
                        Relocate::Relative,
                    ))
                })
                .collect();
        }
        if look == Look::STILL {
            return surfaces.into_iter().map(Frame::Surface).collect();
        }
        // It grows from its middle.
        let middle =
            (at + window.geometry().size.downscale(2).to_point()).to_physical_precise_round(scale);
        let aside = (look.shift * f64::from(area.size.w) * scale).round() as i32;
        surfaces
            .into_iter()
            .map(|surface| {
                let grown = RescaleRenderElement::from_element(surface, middle, look.scale);
                Frame::Moving(RelocateRenderElement::from_element(
                    grown,
                    (aside, 0),
                    Relocate::Relative,
                ))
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
            let opacity = if card || name == "osd" {
                let (opacity, offset) = anim::sheet(since, Instant::now(), name == "osd");
                place.loc.y += offset;
                opacity
            } else {
                Animations::view(since).opacity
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
                // Keep the wallpaper in output coordinates. One logical row per
                // step, no additional textures or frame-sized GPU passes.
                let last = (place.size.h - 1).max(1);
                for y in 0..last {
                    let mut line = place;
                    line.loc.y += y;
                    line.size.h = 1;
                    elements.extend(self.wallpaper_element(
                        renderer,
                        output,
                        Some(line),
                        true,
                        opacity * (1.0 - y as f32 / last as f32),
                    ));
                }
                continue;
            }
            let (body, radius, live) = if name == dock::NAMESPACE {
                (
                    dock::places(surface, place).0,
                    dock::RADIUS,
                    self.dock_covered(output),
                )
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
            let Some(region) = Backdrop::new(body, screen, radius) else {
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

    /// Where the carried window would go, drawn as a tinted frame.
    fn preview_elements(&self, output: &Output) -> Vec<Frame> {
        let Some(preview) = &self.preview else {
            return Vec::new();
        };
        let now = Instant::now();
        let shown = preview
            .since
            .and_then(|since| anim::progress(since, now, motion::STATE))
            .unwrap_or(1.0);
        let accent = Mode::Dark.palette_with(Accent::Nodalix).accent_default;
        let area = preview.hint.at(now).to_f64();
        let (x, y) = (area.loc.x, area.loc.y);
        let (w, h) = (area.size.w, area.size.h);
        let line = 2.0_f64.min(w * 0.25).min(h * 0.25);
        let edges = [
            Area::new((x, y).into(), (w, line).into()),
            Area::new((x, y + h - line).into(), (w, line).into()),
            Area::new((x, y + line).into(), (line, h - line * 2.0).into()),
            Area::new(
                (x + w - line, y + line).into(),
                (line, h - line * 2.0).into(),
            ),
        ];
        let mut elements: Vec<Frame> = edges
            .into_iter()
            .enumerate()
            .map(|(i, edge)| self.solid(output, paint::PREVIEW + 1 + i, edge, accent, shown))
            .collect();
        elements.push(self.solid(output, paint::PREVIEW, area, accent, shown * 0.22));
        elements
    }

    /// Start the clock only after a view has a buffer to show.
    pub fn view_shown(&mut self, output: &Output) {
        self.drop_ghosts();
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
        {
            // Only overlays remain above a settled fullscreen window.
            return self.window_elements(renderer, &window, output);
        } else {
            let mut windows = Vec::new();
            if let Some(shown) = self.launcher_opacity(output) {
                windows.push(self.blurred(renderer, output, shown));
            }
            let area = self.space.output_geometry(output).unwrap_or_default();
            windows.extend(self.ghost_elements(output));
            for window in self.space.elements().rev() {
                if self
                    .space
                    .element_bbox(window)
                    .is_some_and(|bbox| bbox.overlaps(area))
                {
                    windows.extend(self.window_elements(renderer, window, output));
                    if self.carried.as_ref() == Some(window) {
                        windows.extend(self.preview_elements(output));
                    }
                }
            }
            windows
        };
        scene.extend(self.layer_elements(renderer, output, Layer::Bottom, &[]));
        scene.extend(self.layer_elements(renderer, output, Layer::Background, &[]));
        scene.extend(self.wallpaper_element(renderer, output, None, false, 1.0));
        let mut top = self.layer_elements(renderer, output, Layer::Top, &scene);
        top.extend(scene);
        top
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
    pub fn blurred(&self, renderer: &mut GlesRenderer, output: &Output, alpha: f32) -> Frame {
        if let Some(element) = self.wallpaper_element(renderer, output, None, true, alpha) {
            return element;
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
        self.solid(output, paint::COVER, area, color, f64::from(alpha))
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
            .filter_map(|strip| {
                let Some(Frame::Picture(whole)) =
                    self.wallpaper_element(renderer, output, Some(body), true, opacity)
                else {
                    return None;
                };
                let strip = strip.to_physical_precise_round(scale);
                CropRenderElement::from_element(whole, scale, strip).map(Frame::Window)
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
        Some(Animations::view(since).opacity)
    }

    /// Tells the programs on a screen they may draw their next picture.
    pub fn send_frames(&self, output: &Output) {
        let time = self.started.elapsed();
        if let Some(surface) = self.lock_surfaces_of(output) {
            send_frames_surface_tree(&surface, output, time, Some(Duration::ZERO), |_, _| {
                Some(output.clone())
            });
        }
        for window in self.space.elements() {
            window.send_frame(output, time, Some(Duration::ZERO), |_, _| {
                Some(output.clone())
            });
        }
        for layer in layer_map_for_output(output).layers() {
            layer.send_frame(output, time, Some(Duration::ZERO), |_, _| {
                Some(output.clone())
            });
        }
        if let CursorImageStatus::Surface(surface) = &self.cursor {
            send_frames_surface_tree(surface, output, time, Some(Duration::ZERO), |_, _| {
                Some(output.clone())
            });
        }
    }
}
