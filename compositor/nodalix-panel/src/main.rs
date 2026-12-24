// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodalix's top bar. A program of its own on the layer-shell protocol, so that if it fails the
//! session and its windows stay.

mod bar;
mod clock;
mod gl;
mod windows;
mod workspaces;

use std::{process::Command, time::Instant};

use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, ViewportId, pos2, vec2};
use nodalia_theme::{Mode, Palette};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, FrameCallbackData},
    delegate_registry,
    output::{OutputHandler, OutputState},
    reexports::{
        calloop::EventLoop,
        calloop_wayland_source::WaylandSource,
        client::{
            Connection, QueueHandle,
            globals::registry_queue_init,
            protocol::{wl_output, wl_pointer, wl_seat, wl_surface},
        },
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        pointer::{BTN_LEFT, PointerEvent, PointerEventKind, PointerHandler},
    },
    shell::{
        WaylandSurface,
        wlr_layer::{
            Anchor, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure,
        },
    },
};

use crate::{bar::Click, gl::Gl, windows::Windows, workspaces::WorkspaceList};

struct Panel {
    registry: RegistryState,
    outputs: OutputState,
    seats: SeatState,
    seat: Option<wl_seat::WlSeat>,
    pointer: Option<wl_pointer::WlPointer>,

    // Declared before the surface, so that it goes first.
    gl: Option<Gl>,
    layer: LayerSurface,
    connection: Connection,

    ui: egui::Context,
    palette: Palette,
    spanish: bool,
    windows: Windows,
    workspaces: WorkspaceList,
    events: Vec<Event>,
    started: Instant,
    width: u32,
    scale: u32,
    /// Something has changed since the last frame.
    dirty: bool,
    /// The compositor has a frame of ours it has not shown yet.
    waiting: bool,
    /// When the interface asked to be drawn again, for its animations.
    repaint_at: Option<Instant>,
    done: bool,
}

impl Panel {
    fn size(&self) -> [u32; 2] {
        [self.width * self.scale, bar::HEIGHT * self.scale]
    }

    fn draw(&mut self, queue: &QueueHandle<Self>) {
        if self.width == 0 || self.waiting || !self.dirty {
            return;
        }
        let size = self.size();
        let Some(gl) = self.gl.as_mut() else {
            return;
        };
        self.dirty = false;

        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                vec2(self.width as f32, bar::HEIGHT as f32),
            )),
            time: Some(self.started.elapsed().as_secs_f64()),
            events: std::mem::take(&mut self.events),
            ..RawInput::default()
        };
        input
            .viewports
            .entry(ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(self.scale as f32);

        let time = clock::label(chrono::Local::now().naive_local(), self.spanish);
        let entries = self.windows.entries();
        let workspaces = self.workspaces.active();
        let mut clicked = None;
        let frame = self.ui.run_ui(input, |ui| {
            clicked = bar::draw(ui, &self.palette, &workspaces, &entries, &time);
        });
        match clicked {
            Some(Click::Window(id)) => {
                if let Some(seat) = self.seat.as_ref() {
                    self.windows.activate(id, seat);
                }
            }
            Some(Click::Workspace(position)) => self.workspaces.activate(position),
            None => {}
        }
        self.repaint_at = frame
            .viewport_output
            .get(&ViewportId::ROOT)
            .and_then(|view| Instant::now().checked_add(view.repaint_delay));

        let surface = self.layer.wl_surface();
        surface.frame(queue, FrameCallbackData(surface.clone()));
        self.waiting = true;
        if let Err(error) = gl.paint(&self.ui, size, frame) {
            tracing::error!(%error, "could not draw the bar");
            self.done = true;
        }
    }
}

/// Dark or light, as the desktop has it now.
fn mode() -> Mode {
    let scheme = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "color-scheme"])
        .output();
    match scheme {
        Ok(answer) if String::from_utf8_lossy(&answer.stdout).contains("prefer-dark") => Mode::Dark,
        _ => Mode::Light,
    }
}

/// Adwaita Sans, as the rest of Nodalix uses. Nodalia UI's own font stands in without it.
fn font() -> Option<Vec<u8>> {
    let answer = Command::new("fc-match")
        .args(["--format=%{file}", "Adwaita Sans"])
        .output()
        .ok()?;
    std::fs::read(String::from_utf8(answer.stdout).ok()?).ok()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let filter =
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let connection = Connection::connect_to_env()?;
    let (globals, queue) = registry_queue_init::<Panel>(&connection)?;
    let handle = queue.handle();

    let compositor = CompositorState::bind(&globals, &handle)?;
    let shell = LayerShell::bind(&globals, &handle)?;
    let surface = compositor.create_surface(&handle);
    let layer = shell.create_layer_surface(&handle, surface, Layer::Top, Some("panel"), None);
    layer.set_anchor(Anchor::TOP | Anchor::LEFT | Anchor::RIGHT);
    layer.set_size(0, bar::HEIGHT);
    layer.set_exclusive_zone(bar::HEIGHT as i32);
    layer.commit();

    let ui = egui::Context::default();
    let palette = bar::install(&ui, mode(), font());
    let mut panel = Panel {
        registry: RegistryState::new(&globals),
        outputs: OutputState::new(&globals, &handle),
        seats: SeatState::new(&globals, &handle),
        seat: None,
        pointer: None,
        gl: None,
        layer,
        connection: connection.clone(),
        ui,
        palette,
        spanish: clock::spanish(|name| std::env::var(name).ok()),
        windows: Windows::bind(&globals, &handle),
        workspaces: WorkspaceList::bind(&globals, &handle),
        events: Vec::new(),
        started: Instant::now(),
        width: 0,
        scale: 1,
        dirty: true,
        waiting: false,
        repaint_at: None,
        done: false,
    };

    let mut event_loop: EventLoop<Panel> = EventLoop::try_new()?;
    WaylandSource::new(connection, queue).insert(event_loop.handle())?;

    let mut minute = String::new();
    while !panel.done {
        let now = chrono::Local::now().naive_local();
        let mut wait = clock::until_next_minute(now);
        if let Some(at) = panel.repaint_at {
            wait = wait.min(at.saturating_duration_since(Instant::now()));
        }
        // Nothing to wait for while a frame is ready to be drawn.
        if panel.dirty && !panel.waiting && panel.width > 0 {
            wait = std::time::Duration::ZERO;
        }
        event_loop.dispatch(wait, &mut panel)?;

        let label = clock::label(chrono::Local::now().naive_local(), panel.spanish);
        if label != minute {
            minute = label;
            panel.dirty = true;
        }
        if panel.repaint_at.is_some_and(|at| at <= Instant::now()) {
            panel.repaint_at = None;
            panel.dirty = true;
        }
        panel.draw(&handle);
    }
    Ok(())
}

impl CompositorHandler for Panel {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        factor: i32,
    ) {
        self.scale = u32::try_from(factor).unwrap_or(1).max(1);
        surface.set_buffer_scale(factor.max(1));
        if let Some(gl) = &self.gl {
            gl.resize(self.size());
        }
        self.dirty = true;
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }

    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {
        self.waiting = false;
    }

    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }

    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl LayerShellHandler for Panel {
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &LayerSurface) {
        self.done = true;
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _: u32,
    ) {
        self.width = configure.new_size.0;
        self.dirty = true;
        if let Some(gl) = &self.gl {
            gl.resize(self.size());
            return;
        }
        match Gl::new(&self.connection, layer.wl_surface(), self.size()) {
            Ok(gl) => self.gl = Some(gl),
            Err(error) => {
                tracing::error!(%error, "could not start drawing");
                self.done = true;
            }
        }
    }
}

impl SeatHandler for Panel {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }

    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}

    fn new_capability(
        &mut self,
        _: &Connection,
        queue: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seats.get_pointer(queue, &seat).ok();
            self.seat = Some(seat);
        }
    }

    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer
            && let Some(pointer) = self.pointer.take()
        {
            pointer.release();
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl PointerHandler for Panel {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for event in events {
            if &event.surface != self.layer.wl_surface() {
                continue;
            }
            let at = pos2(event.position.0 as f32, event.position.1 as f32);
            let button = |pressed| Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            match event.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    self.events.push(Event::PointerMoved(at));
                }
                PointerEventKind::Leave { .. } => self.events.push(Event::PointerGone),
                PointerEventKind::Press {
                    button: BTN_LEFT, ..
                } => self.events.push(button(true)),
                PointerEventKind::Release {
                    button: BTN_LEFT, ..
                } => self.events.push(button(false)),
                _ => continue,
            }
            self.dirty = true;
        }
    }
}

impl OutputHandler for Panel {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }

    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl ProvidesRegistryState for Panel {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }

    registry_handlers![OutputState, SeatState];
}

delegate_registry!(Panel);
smithay_client_toolkit::delegate_dispatch2!(Panel);
