// SPDX-License-Identifier: GPL-3.0-or-later
//! The bar's drawing surface: OpenGL ES on a Wayland surface, painted by Nodalia UI.

use std::{error::Error, ffi::CString, num::NonZeroU32, ptr::NonNull, sync::Arc};

use glow::HasContext;
use glutin::{
    api::egl::{context::PossiblyCurrentContext, display::Display, surface::Surface},
    config::ConfigTemplateBuilder,
    context::{ContextApi, ContextAttributesBuilder},
    prelude::*,
    surface::{SurfaceAttributesBuilder, SwapInterval, WindowSurface},
};
use raw_window_handle::{
    RawDisplayHandle, RawWindowHandle, WaylandDisplayHandle, WaylandWindowHandle,
};
use smithay_client_toolkit::reexports::client::{Connection, Proxy, protocol::wl_surface};

pub struct Gl {
    surface: Surface<WindowSurface>,
    context: PossiblyCurrentContext,
    gl: Arc<glow::Context>,
    painter: egui_glow::Painter,
}

fn side(pixels: u32) -> NonZeroU32 {
    NonZeroU32::new(pixels).unwrap_or(NonZeroU32::MIN)
}

impl Gl {
    pub fn new(
        connection: &Connection,
        wayland_surface: &wl_surface::WlSurface,
        size: [u32; 2],
    ) -> Result<Self, Box<dyn Error>> {
        let display = NonNull::new(connection.backend().display_ptr().cast())
            .ok_or("no connection to the screen")?;
        let window =
            NonNull::new(wayland_surface.id().as_ptr().cast()).ok_or("the surface is gone")?;
        let display = RawDisplayHandle::Wayland(WaylandDisplayHandle::new(display));
        let window = RawWindowHandle::Wayland(WaylandWindowHandle::new(window));

        // SAFETY: the display and the surface are those of a live connection, and both outlive
        // what is made here: the caller drops this before the surface.
        unsafe {
            let display = Display::new(display)?;
            let template = ConfigTemplateBuilder::new().with_alpha_size(8).build();
            let config = display
                .find_configs(template)?
                .next()
                .ok_or("no suitable graphics configuration")?;
            let attributes = ContextAttributesBuilder::new()
                .with_context_api(ContextApi::Gles(None))
                .build(Some(window));
            let context = display.create_context(&config, &attributes)?;
            let attributes = SurfaceAttributesBuilder::<WindowSurface>::new().build(
                window,
                side(size[0]),
                side(size[1]),
            );
            let surface = display.create_window_surface(&config, &attributes)?;
            let context = context.make_current(&surface)?;
            // The bar paces itself with the compositor's frame callbacks.
            surface.set_swap_interval(&context, SwapInterval::DontWait)?;
            let gl = Arc::new(glow::Context::from_loader_function(|name| {
                CString::new(name).map_or(std::ptr::null(), |name| display.get_proc_address(&name))
            }));
            let painter = egui_glow::Painter::new(Arc::clone(&gl), "", None, true)?;
            Ok(Self {
                surface,
                context,
                gl,
                painter,
            })
        }
    }

    pub fn resize(&self, size: [u32; 2]) {
        self.surface
            .resize(&self.context, side(size[0]), side(size[1]));
    }

    /// Paints one frame and hands it to the compositor, which commits the surface.
    pub fn paint(
        &mut self,
        ctx: &egui::Context,
        size: [u32; 2],
        mut frame: egui::FullOutput,
    ) -> Result<(), Box<dyn Error>> {
        // A part on several screens has a context for each.
        self.context.make_current(&self.surface)?;
        let primitives = ctx.tessellate(frame.shapes, frame.pixels_per_point);
        // SAFETY: the context is current on this thread, the only one that draws.
        unsafe {
            self.gl.clear_color(0.0, 0.0, 0.0, 0.0);
            self.gl.clear(glow::COLOR_BUFFER_BIT);
        }
        self.painter.paint_and_update_textures(
            size,
            frame.pixels_per_point,
            &primitives,
            &mut frame.textures_delta,
        );
        self.surface.swap_buffers(&self.context)?;
        Ok(())
    }
}

impl Drop for Gl {
    fn drop(&mut self) {
        // What the painter frees belongs to this context, not to the last one drawn with.
        if let Err(error) = self.context.make_current(&self.surface) {
            tracing::warn!(%error, "could not clean up after drawing");
            return;
        }
        self.painter.destroy();
        // Left current, EGL would hold on to the surface and the context after they are
        // dropped, with the window under them gone.
        if let Err(error) = self.context.make_not_current_in_place() {
            tracing::warn!(%error, "could not let go of the drawing");
        }
    }
}
