// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs one part of the shell: a layer-shell surface, its input and its frames. It draws only
//! when something has changed, so an idle shell uses no processor.

use std::{
    error::Error,
    time::{Duration, Instant},
};
use zeroize::Zeroize;

use egui::{
    Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, RawInput, Rect,
    TouchPhase, ViewportId, pos2, vec2,
};
use nodalia_theme::Palette;
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, FrameCallbackData, Region},
    delegate_registry,
    output::{OutputHandler, OutputState},
    reexports::{
        calloop::{EventLoop, LoopHandle, channel},
        calloop_wayland_source::WaylandSource,
        client::{
            Connection, QueueHandle,
            globals::{GlobalList, registry_queue_init},
            protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_surface},
        },
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        Capability, SeatHandler, SeatState,
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers as Held, RawModifiers},
        pointer::{
            BTN_LEFT, BTN_MIDDLE, BTN_RIGHT, PointerEvent, PointerEventKind, PointerHandler,
        },
    },
    shell::{
        WaylandSurface,
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
    },
};

use crate::{
    gl::Gl,
    theme,
    watch::{self, Watch},
};

/// One part of the shell.
pub trait App: Sized + 'static {
    /// Whether it stays on long enough to have to change with the desktop's light or dark.
    const LASTS: bool = false;

    /// Takes a key press, with what it writes, before egui sees it: for a password, which
    /// egui would keep copies of. `true` keeps it from egui.
    fn typed(&mut self, _key: Option<Key>, _text: &str) -> bool {
        false
    }

    /// Draws one frame. `false` closes the program.
    fn ui(&mut self, ui: &mut egui::Ui, palette: &Palette, seat: Option<&wl_seat::WlSeat>) -> bool;

    /// How long until it changes with nobody touching it, as a clock does.
    fn next_change(&self) -> Option<Duration> {
        None
    }

    /// How big it wants to be and where it takes the pointer, for a part that grows and
    /// shrinks with what it holds.
    fn shape(&self) -> Option<Shape> {
        None
    }

    /// Lets the part listen to something of its own.
    fn watch(&mut self, _: &LoopHandle<'static, Host<Self>>) {}
}

/// The size of a part and where it answers to the pointer, in logical pixels. Rectangles are
/// left, top, width and height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub size: (u32, u32),
    /// What can be seen of the part. The engine reads it from the input region, where it
    /// goes first, to know where to blur and what a window covers.
    pub body: [i32; 4],
    /// Something that also answers for now, such as an open menu.
    pub extra: Option<[i32; 4]>,
}

/// Where the part sits on the screen.
pub struct Surface {
    pub namespace: &'static str,
    pub layer: Layer,
    pub anchor: Anchor,
    /// In logical pixels; 0 fills the width between the anchors.
    pub width: u32,
    /// In logical pixels; 0 fills the height between the anchors.
    pub height: u32,
    /// The room left under it.
    pub margin_bottom: i32,
    pub exclusive_zone: i32,
    pub keyboard: KeyboardInteractivity,
}

pub struct Host<A: App> {
    pub app: A,
    registry: RegistryState,
    outputs: OutputState,
    seats: SeatState,
    seat: Option<wl_seat::WlSeat>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    loop_handle: LoopHandle<'static, Host<A>>,

    // Declared before the surface, so that it goes first.
    gl: Option<Gl>,
    layer: LayerSurface,
    connection: Connection,
    compositor: CompositorState,
    /// What the compositor was last told of the part's shape.
    shape: Option<Shape>,

    ui: egui::Context,
    palette: Palette,
    events: Vec<Event>,
    modifiers: Modifiers,
    started: Instant,
    size: [u32; 2],
    scale: u32,
    /// Something has changed since the last frame.
    dirty: bool,
    /// The compositor has a frame of ours it has not shown yet.
    waiting: bool,
    /// When the interface asked to be drawn again, for its animations.
    repaint_at: Option<Instant>,
    done: bool,
}

/// The keys the interface acts on by name. The rest arrives as text.
fn key(keysym: Keysym) -> Option<Key> {
    Some(match keysym {
        Keysym::Return | Keysym::KP_Enter => Key::Enter,
        Keysym::Escape => Key::Escape,
        Keysym::BackSpace => Key::Backspace,
        Keysym::Delete => Key::Delete,
        Keysym::Tab => Key::Tab,
        Keysym::Left => Key::ArrowLeft,
        Keysym::Right => Key::ArrowRight,
        Keysym::Up => Key::ArrowUp,
        Keysym::Down => Key::ArrowDown,
        Keysym::Home => Key::Home,
        Keysym::End => Key::End,
        _ => return None,
    })
}

/// What a key press writes, if it writes anything.
pub fn text(utf8: Option<String>, modifiers: Modifiers) -> Option<String> {
    utf8.filter(|text| {
        !modifiers.ctrl && !modifiers.alt && !text.is_empty() && !text.chars().any(char::is_control)
    })
}

impl<A: App> Host<A> {
    /// Asks for a new frame.
    pub fn redraw(&mut self) {
        self.dirty = true;
    }

    fn pixels(&self) -> [u32; 2] {
        [self.size[0] * self.scale, self.size[1] * self.scale]
    }

    fn pressed(&mut self, event: KeyEvent) {
        let pressed = key(event.keysym);
        let mut written = text(event.utf8, self.modifiers);
        if self
            .app
            .typed(pressed, written.as_deref().unwrap_or_default())
        {
            // Not left lying about once whoever wanted it has it.
            written.zeroize();
            self.dirty = true;
            return;
        }
        if let Some(key) = pressed {
            self.events.push(Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: self.modifiers,
            });
        }
        if let Some(text) = written {
            self.events.push(Event::Text(text));
        }
        self.dirty = true;
    }

    /// Tells the compositor when the part's size or the place it answers to has changed. It
    /// goes with the next frame.
    fn reshape(&mut self) {
        let Some(shape) = self.app.shape() else {
            return;
        };
        if self.shape == Some(shape) {
            return;
        }
        if self.shape.is_none_or(|told| told.size != shape.size) {
            self.layer.set_size(shape.size.0, shape.size.1);
        }
        match Region::new(&self.compositor) {
            Ok(region) => {
                for [left, top, width, height] in
                    [Some(shape.body), shape.extra].into_iter().flatten()
                {
                    region.add(left, top, width, height);
                }
                self.layer
                    .wl_surface()
                    .set_input_region(Some(region.wl_region()));
            }
            Err(error) => tracing::warn!(%error, "could not limit where the part answers"),
        }
        self.shape = Some(shape);
    }

    fn draw(&mut self, queue: &QueueHandle<Self>) {
        if self.size.contains(&0) || self.waiting || !self.dirty {
            return;
        }
        let size = self.pixels();
        if self.gl.is_none() {
            return;
        }
        self.dirty = false;

        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                vec2(self.size[0] as f32, self.size[1] as f32),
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

        let mut open = true;
        let frame = self.ui.run_ui(input, |ui| {
            open = self.app.ui(ui, &self.palette, self.seat.as_ref());
        });
        self.repaint_at = frame
            .viewport_output
            .get(&ViewportId::ROOT)
            .and_then(|view| Instant::now().checked_add(view.repaint_delay));
        self.done |= !open;
        self.reshape();

        let surface = self.layer.wl_surface();
        surface.frame(queue, FrameCallbackData(surface.clone()));
        self.waiting = true;
        let Some(gl) = self.gl.as_mut() else {
            return;
        };
        if let Err(error) = gl.paint(&self.ui, size, frame) {
            tracing::error!(%error, "could not draw");
            self.done = true;
        }
    }
}

/// Takes on the desktop's light or dark whenever it changes.
fn follow_theme<A: App>(handle: &LoopHandle<'static, Host<A>>) -> Option<Watch> {
    let arguments = ["monitor", "org.gnome.desktop.interface", "color-scheme"];
    let (watching, changes) = watch::lines("gsettings", &arguments)?;
    let added = handle.insert_source(changes, |event, (), host: &mut Host<A>| {
        if let channel::Event::Msg(()) = event {
            host.palette = theme::install(&host.ui, theme::mode(), None);
            host.redraw();
        }
    });
    added
        .map_err(|error| tracing::warn!(%error, "the theme is not followed"))
        .ok()?;
    Some(watching)
}

/// Puts the part on the screen and runs it until it closes. `make` asks for whatever else the
/// part needs from the compositor.
pub fn run<A: App>(
    surface: Surface,
    make: impl FnOnce(&GlobalList, &QueueHandle<Host<A>>) -> A,
) -> Result<(), Box<dyn Error>> {
    let connection = Connection::connect_to_env()?;
    let (globals, queue) = registry_queue_init::<Host<A>>(&connection)?;
    let handle = queue.handle();

    let compositor = CompositorState::bind(&globals, &handle)?;
    let shell = LayerShell::bind(&globals, &handle)?;
    let wayland_surface = compositor.create_surface(&handle);
    let layer = shell.create_layer_surface(
        &handle,
        wayland_surface,
        surface.layer,
        Some(surface.namespace),
        None,
    );
    layer.set_anchor(surface.anchor);
    let mut app = make(&globals, &handle);
    let shape = app.shape();
    let [width, height] = shape.map_or([surface.width, surface.height], |shape| {
        [shape.size.0, shape.size.1]
    });
    layer.set_size(width, height);
    layer.set_margin(0, 0, surface.margin_bottom, 0);
    layer.set_exclusive_zone(surface.exclusive_zone);
    layer.set_keyboard_interactivity(surface.keyboard);
    layer.commit();

    let ui = egui::Context::default();
    let palette = theme::install(&ui, theme::mode(), theme::font());
    let mut event_loop: EventLoop<'static, Host<A>> = EventLoop::try_new()?;
    app.watch(&event_loop.handle());
    let _theme = A::LASTS
        .then(|| follow_theme(&event_loop.handle()))
        .flatten();
    let mut host = Host {
        app,
        registry: RegistryState::new(&globals),
        outputs: OutputState::new(&globals, &handle),
        seats: SeatState::new(&globals, &handle),
        seat: None,
        pointer: None,
        keyboard: None,
        loop_handle: event_loop.handle(),
        gl: None,
        layer,
        connection: connection.clone(),
        compositor,
        shape: None,
        ui,
        palette,
        events: Vec::new(),
        modifiers: Modifiers::NONE,
        started: Instant::now(),
        size: [0, 0],
        scale: 1,
        dirty: true,
        waiting: false,
        repaint_at: None,
        done: false,
    };
    WaylandSource::new(connection, queue).insert(event_loop.handle())?;

    while !host.done {
        let change = host
            .app
            .next_change()
            .and_then(|wait| Instant::now().checked_add(wait));
        let deadline = [change, host.repaint_at].into_iter().flatten().min();
        let ready = host.dirty && !host.waiting && !host.size.contains(&0);
        let wait = if ready {
            Some(Duration::ZERO)
        } else {
            deadline.map(|at| at.saturating_duration_since(Instant::now()))
        };
        event_loop.dispatch(wait, &mut host)?;
        if deadline.is_some_and(|at| at <= Instant::now()) {
            host.repaint_at = None;
            host.dirty = true;
        }
        host.draw(&handle);
    }
    Ok(())
}

impl<A: App> CompositorHandler for Host<A> {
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
            gl.resize(self.pixels());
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

impl<A: App> LayerShellHandler for Host<A> {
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
        self.size = [configure.new_size.0, configure.new_size.1];
        self.dirty = true;
        if let Some(gl) = &self.gl {
            gl.resize(self.pixels());
            return;
        }
        match Gl::new(&self.connection, layer.wl_surface(), self.pixels()) {
            Ok(gl) => self.gl = Some(gl),
            Err(error) => {
                tracing::error!(%error, "could not start drawing");
                self.done = true;
            }
        }
    }
}

impl<A: App> SeatHandler for Host<A> {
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
            self.seat = Some(seat.clone());
        }
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            let repeat = self.seats.get_keyboard_with_repeat(
                queue,
                &seat,
                None,
                self.loop_handle.clone(),
                Box::new(|host: &mut Self, _, event| host.pressed(event)),
            );
            self.keyboard = repeat.ok();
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
        if capability == Capability::Keyboard
            && let Some(keyboard) = self.keyboard.take()
        {
            keyboard.release();
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl<A: App> KeyboardHandler for Host<A> {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
        self.events.push(Event::WindowFocused(true));
        self.dirty = true;
    }

    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
    ) {
        self.events.push(Event::WindowFocused(false));
        self.dirty = true;
    }

    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.pressed(event);
    }

    fn repeat_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.pressed(event);
    }

    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _: KeyEvent,
    ) {
    }

    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        held: Held,
        _: RawModifiers,
        _: u32,
    ) {
        self.modifiers = Modifiers {
            alt: held.alt,
            ctrl: held.ctrl,
            shift: held.shift,
            mac_cmd: false,
            command: held.ctrl,
        };
        self.events.push(Event::ModifiersChanged(self.modifiers));
    }
}

impl<A: App> PointerHandler for Host<A> {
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
            let pressed_button = |code| match code {
                BTN_LEFT => Some(PointerButton::Primary),
                BTN_RIGHT => Some(PointerButton::Secondary),
                BTN_MIDDLE => Some(PointerButton::Middle),
                _ => None,
            };
            let button = |button, pressed| Event::PointerButton {
                pos: at,
                button,
                pressed,
                modifiers: Modifiers::NONE,
            };
            match event.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    self.events.push(Event::PointerMoved(at));
                }
                PointerEventKind::Leave { .. } => self.events.push(Event::PointerGone),
                PointerEventKind::Press { button: code, .. } => {
                    let Some(pressed) = pressed_button(code) else {
                        continue;
                    };
                    self.events.push(button(pressed, true));
                }
                PointerEventKind::Release { button: code, .. } => {
                    let Some(released) = pressed_button(code) else {
                        continue;
                    };
                    self.events.push(button(released, false));
                }
                PointerEventKind::Axis {
                    horizontal,
                    vertical,
                    ..
                } => self.events.push(Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta: vec2(-horizontal.absolute as f32, -vertical.absolute as f32),
                    modifiers: self.modifiers,
                    phase: TouchPhase::Move,
                    source: MouseWheelSource::Unknown,
                }),
            }
            self.dirty = true;
        }
    }
}

impl<A: App> OutputHandler for Host<A> {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }

    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl<A: App> ProvidesRegistryState for Host<A> {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }

    registry_handlers![OutputState, SeatState];
}

delegate_registry!(@<A: App> Host<A>);
smithay_client_toolkit::delegate_dispatch2!(@<A: App> Host<A>);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_and_control_characters_write_nothing() {
        let plain = Modifiers::NONE;
        assert_eq!(text(Some("ñ".into()), plain), Some("ñ".into()));
        assert_eq!(text(Some("\r".into()), plain), None);
        assert_eq!(
            text(
                Some("a".into()),
                Modifiers {
                    ctrl: true,
                    ..plain
                }
            ),
            None
        );
        assert_eq!(text(None, plain), None);
    }
}
