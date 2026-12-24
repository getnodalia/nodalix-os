// SPDX-License-Identifier: GPL-3.0-or-later
//! The engine inside a window of another desktop.

use std::time::Duration;

use smithay::{
    backend::{
        renderer::{
            ImportDma,
            damage::OutputDamageTracker,
            element::{
                AsRenderElements, Kind,
                surface::{WaylandSurfaceRenderElement, render_elements_from_surface_tree},
            },
            gles::GlesRenderer,
        },
        winit::{self, WinitEvent},
    },
    desktop::{
        layer_map_for_output,
        space::{SpaceRenderElements, space_render_elements},
    },
    input::pointer::{CursorImageStatus, CursorImageSurfaceData},
    output::{Mode, Output, PhysicalProperties, Scale, Subpixel},
    reexports::{calloop::EventLoop, winit::window::Window as HostWindow},
    utils::{Rectangle, Transform},
    wayland::{compositor, shell::wlr_layer::Layer},
};

use crate::{State, binds::Modifier};

/// The colour behind everything, until there is a wallpaper.
const BACKGROUND: [f32; 4] = [0.075, 0.08, 0.1, 1.0];

smithay::backend::renderer::element::render_elements! {
    Frame<=GlesRenderer>;
    Cursor=WaylandSurfaceRenderElement<GlesRenderer>,
    Desktop=SpaceRenderElements<GlesRenderer, WaylandSurfaceRenderElement<GlesRenderer>>,
}

pub fn init(
    event_loop: &mut EventLoop<'static, State>,
    state: &mut State,
) -> Result<(), Box<dyn std::error::Error>> {
    let (mut backend, events) = winit::init::<GlesRenderer>()?;
    backend.window().set_title("Nodalix");

    let output = Output::new(
        "nodalix-1".into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "Nodalix".into(),
            model: "Window".into(),
            serial_number: "1".into(),
        },
    );
    output.create_global::<State>(&state.display_handle);
    let mode = Mode {
        size: backend.window_size(),
        refresh: 60_000,
    };
    let scale = backend.window().scale_factor();
    output.change_current_state(
        Some(mode),
        Some(Transform::Flipped180),
        Some(Scale::Fractional(scale)),
        Some((0, 0).into()),
    );
    output.set_preferred(mode);
    state.space.map_output(&output, (0, 0));

    // Programs that draw with the graphics card hand their pictures over this way.
    let formats = backend.renderer().dmabuf_formats();
    state
        .dmabuf_state
        .create_global::<State>(&state.display_handle, formats);

    state.modifier = Modifier::Alt;
    state.backend = Some(backend);
    let mut damage = OutputDamageTracker::from_output(&output);

    event_loop
        .handle()
        .insert_source(events, move |event, (), state| match event {
            WinitEvent::Resized { size, scale_factor } => {
                let mode = Mode {
                    size,
                    refresh: 60_000,
                };
                output.change_current_state(
                    Some(mode),
                    None,
                    Some(Scale::Fractional(scale_factor)),
                    None,
                );
                output.set_preferred(mode);
                layer_map_for_output(&output).arrange();
                state.fit_snapped(&output);
                state.queue_redraw();
            }
            WinitEvent::Input(event) => state.handle_input(event),
            WinitEvent::Redraw => {
                if let Err(error) = state.draw(&output, &mut damage) {
                    tracing::warn!(%error, "could not draw");
                }
            }
            WinitEvent::CloseRequested => state.loop_signal.stop(),
            WinitEvent::Focus(_) => {}
        })?;
    Ok(())
}

impl State {
    fn draw(
        &mut self,
        output: &Output,
        damage: &mut OutputDamageTracker,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let scale = output.current_scale().fractional_scale();
        let fullscreen = self.fullscreen_on(output);
        let pointer = self
            .seat
            .get_pointer()
            .map(|p| p.current_location())
            .unwrap_or_default();
        let Some(backend) = self.backend.as_mut() else {
            return Ok(());
        };

        // The desktop outside draws the pointer, unless a program brings its own.
        let host: &dyn HostWindow = backend.window();
        match &self.cursor {
            CursorImageStatus::Hidden | CursorImageStatus::Surface(_) => {
                host.set_cursor_visible(false)
            }
            CursorImageStatus::Named(icon) => {
                host.set_cursor_visible(true);
                host.set_cursor((*icon).into());
            }
        }

        let age = backend.buffer_age().unwrap_or(0);
        let region = {
            let (renderer, mut framebuffer) = backend.bind()?;
            let mut elements: Vec<Frame> = Vec::new();
            if let CursorImageStatus::Surface(surface) = &self.cursor {
                let hotspot = compositor::with_states(surface, |states| {
                    states
                        .data_map
                        .get::<CursorImageSurfaceData>()
                        .and_then(|data| data.lock().ok().map(|data| data.hotspot))
                        .unwrap_or_default()
                });
                let at = (pointer - hotspot.to_f64())
                    .to_physical(scale)
                    .to_i32_round();
                elements.extend(render_elements_from_surface_tree::<_, WaylandSurfaceRenderElement<GlesRenderer>>(
                    renderer, surface, at, scale, 1.0, Kind::Cursor,
                ).into_iter().map(Frame::Cursor));
            }
            if let Some(window) = &fullscreen {
                // Only the window, and over it only what belongs on the overlay layer.
                let map = layer_map_for_output(output);
                for layer in map.layers_on(Layer::Overlay).rev() {
                    let Some(place) = map.layer_geometry(layer) else {
                        continue;
                    };
                    elements.extend(
                        layer
                            .render_elements::<WaylandSurfaceRenderElement<GlesRenderer>>(
                                renderer,
                                place.loc.to_physical_precise_round(scale),
                                scale.into(),
                                1.0,
                            )
                            .into_iter()
                            .map(Frame::Cursor),
                    );
                }
                let origin = self.space.output_geometry(output).unwrap_or_default().loc;
                let at = self.space.element_location(window).unwrap_or_default()
                    - origin
                    - window.geometry().loc;
                elements.extend(
                    window
                        .render_elements::<WaylandSurfaceRenderElement<GlesRenderer>>(
                            renderer,
                            at.to_physical_precise_round(scale),
                            scale.into(),
                            1.0,
                        )
                        .into_iter()
                        .map(Frame::Cursor),
                );
            } else {
                elements.extend(
                    space_render_elements(renderer, [&self.space], output, 1.0)?
                        .into_iter()
                        .map(Frame::Desktop),
                );
            }
            let result =
                damage.render_output(renderer, &mut framebuffer, age, &elements, BACKGROUND)?;
            result.damage.cloned()
        };
        let whole = [Rectangle::from_size(backend.window_size())];
        backend.submit(Some(region.as_deref().unwrap_or(&whole)))?;

        // Tell every program it may draw its next picture.
        let time = self.started.elapsed();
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
            smithay::desktop::utils::send_frames_surface_tree(
                surface,
                output,
                time,
                Some(Duration::ZERO),
                |_, _| Some(output.clone()),
            );
        }
        Ok(())
    }
}
