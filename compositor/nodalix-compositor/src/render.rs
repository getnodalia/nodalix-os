// SPDX-License-Identifier: GPL-3.0-or-later
//! What goes on a screen, whichever way the engine is running.

use std::time::Duration;

use smithay::{
    backend::renderer::{
        element::{
            AsRenderElements, Kind,
            memory::MemoryRenderBufferRenderElement,
            surface::{WaylandSurfaceRenderElement, render_elements_from_surface_tree},
        },
        gles::GlesRenderer,
    },
    desktop::{
        layer_map_for_output,
        space::{SpaceRenderElements, space_render_elements},
        utils::send_frames_surface_tree,
    },
    input::pointer::{CursorImageStatus, CursorImageSurfaceData},
    output::Output,
    utils::{Logical, Point},
    wayland::{compositor, shell::wlr_layer::Layer},
};

use crate::State;

/// The colour behind everything, until there is a wallpaper.
pub const BACKGROUND: [f32; 4] = [0.075, 0.08, 0.1, 1.0];

smithay::backend::renderer::element::render_elements! {
    pub Frame<=GlesRenderer>;
    Surface=WaylandSurfaceRenderElement<GlesRenderer>,
    Desktop=SpaceRenderElements<GlesRenderer, WaylandSurfaceRenderElement<GlesRenderer>>,
    Pointer=MemoryRenderBufferRenderElement<GlesRenderer>,
}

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

    /// Everything on a screen but the pointer, from the front to the back.
    pub fn screen_elements(
        &self,
        renderer: &mut GlesRenderer,
        output: &Output,
    ) -> Result<Vec<Frame>, Box<dyn std::error::Error>> {
        let scale = output.current_scale().fractional_scale();
        let Some(window) = self.fullscreen_on(output) else {
            return Ok(space_render_elements(renderer, [&self.space], output, 1.0)?
                .into_iter()
                .map(Frame::Desktop)
                .collect());
        };
        // Only the window, and over it only what belongs on the overlay layer.
        let mut elements = Vec::new();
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
                    .map(Frame::Surface),
            );
        }
        let origin = self.space.output_geometry(output).unwrap_or_default().loc;
        let at = self.space.element_location(&window).unwrap_or_default()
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
                .map(Frame::Surface),
        );
        Ok(elements)
    }

    /// Tells the programs on a screen they may draw their next picture.
    pub fn send_frames(&self, output: &Output) {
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
            send_frames_surface_tree(surface, output, time, Some(Duration::ZERO), |_, _| {
                Some(output.clone())
            });
        }
    }
}
