// SPDX-License-Identifier: GPL-3.0-or-later
//! The engine inside a window of another desktop.

use smithay::{
    backend::{
        input::InputEvent,
        renderer::{ImportDma, damage::OutputDamageTracker, gles::GlesRenderer},
        winit::{self, WinitEvent},
    },
    desktop::layer_map_for_output,
    input::pointer::CursorImageStatus,
    output::{Mode, Output, PhysicalProperties, Scale, Subpixel},
    reexports::{calloop::EventLoop, winit::window::Window as HostWindow},
    utils::{Rectangle, Transform},
};

use crate::{State, binds::Modifier, cursor::Cursors, render::BACKGROUND, state::Backend};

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
    state.backend = Some(Backend::Nested(Box::new(backend)));
    let mut damage = OutputDamageTracker::from_output(&output);
    let mut cursors = Cursors::new();
    let mut pointer_here = false;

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
                state.wallpaper_source.resize(state.largest_screen());
                state.queue_redraw();
            }
            WinitEvent::Input(event) => {
                if matches!(event, InputEvent::PointerMotionAbsolute { .. }) {
                    pointer_here = true;
                }
                state.handle_input(event);
            }
            WinitEvent::Redraw => {
                if let Err(error) =
                    state.draw(&output, &mut damage, pointer_here.then_some(&mut cursors))
                {
                    tracing::warn!(%error, "could not draw");
                }
            }
            WinitEvent::CloseRequested => state.loop_signal.stop(),
            WinitEvent::Focus(focused) => {
                if !focused && pointer_here {
                    pointer_here = false;
                    state.queue_redraw();
                }
            }
        })?;
    Ok(())
}

impl State {
    fn draw(
        &mut self,
        output: &Output,
        damage: &mut OutputDamageTracker,
        cursors: Option<&mut Cursors>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        self.prepare_scene();
        self.view_shown(output);
        // Taken out while drawing, which also needs the rest of the engine.
        let Some(Backend::Nested(mut backend)) = self.backend.take() else {
            return Ok(());
        };

        // Use the physical backend's themed pointer once the mouse has
        // entered. Until then avoid an extra cursor stuck at the origin.
        let host: &dyn HostWindow = backend.window();
        host.set_cursor_visible(
            cursors.is_none() && !matches!(self.cursor, CursorImageStatus::Hidden),
        );

        let age = backend.buffer_age().unwrap_or(0);
        let region = (|| {
            let (renderer, mut framebuffer) = backend.bind()?;
            let mut elements = cursors
                .map(|cursors| self.pointer_elements(renderer, cursors, output))
                .unwrap_or_default();
            elements.extend(self.screen_elements(renderer, output));
            let result =
                damage.render_output(renderer, &mut framebuffer, age, &elements, BACKGROUND)?;
            Ok::<_, Box<dyn std::error::Error>>(result.damage.cloned())
        })();
        let changed = matches!(&region, Ok(Some(_)));
        let drawn = region.and_then(|region| {
            let whole = [Rectangle::from_size(backend.window_size())];
            backend.submit(Some(region.as_deref().unwrap_or(&whole)))?;
            Ok(())
        });
        if drawn.is_ok() {
            self.serve_captures(backend.renderer(), output, changed);
        }
        self.backend = Some(Backend::Nested(backend));
        drawn?;
        self.lock_drawn();
        self.send_frames(output);
        if self.animations.moving() || self.edge_animating() {
            self.queue_redraw();
        }
        Ok(())
    }
}
