// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs one part of the shell: its layer-shell surfaces, their input and their frames. It draws
//! only when something has changed, so an idle shell uses no processor.

mod keys;
mod scale;
use keys::Keys;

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
            AxisScroll, BTN_LEFT, BTN_MIDDLE, BTN_RIGHT, PointerEvent, PointerEventKind,
            PointerHandler,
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

/// Which of a part's surfaces is meant. A part that is on every screen has one for each.
pub type Screen = u32;

/// One part of the shell.
pub trait App: Sized + 'static {
    /// Whether it stays on long enough to have to change with the desktop's light or dark.
    const LASTS: bool = false;

    /// Only clients displaying application icons need their appearance subscription.
    const APP_ICONS: bool = false;

    /// Logical points per mouse-wheel notch, for views with an explicit row size.
    fn wheel_step(&self) -> Option<f32> {
        None
    }

    /// Drop only derived artwork when the desktop switches theme.
    fn icons_changed(&mut self) {}

    /// Says which surface is about to be drawn, measured or typed into, for a part that keeps
    /// something for each screen.
    fn turn_to(&mut self, _screen: Screen) {}

    /// A surface has gone, and what was kept for it can go.
    fn forget(&mut self, _screen: Screen) {}

    /// Says which screen a new surface was put on, by the screen's name.
    fn placed(&mut self, _screen: Screen, _name: &str) {}

    /// Logical width available to a content-sized surface, including later mode changes.
    fn available(&mut self, _screen: Screen, _width: u32) {}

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

    /// Independent, non-contiguous parts of a single surface, such as desktop widgets.
    fn islands(&self) -> &[[i32; 4]] {
        &[]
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

impl Shape {
    /// Keep a full-size layer for outside clicks, but give the compositor
    /// the actual menu as the first rectangle, like the dock.
    pub fn card(body: Rect, whole: Rect) -> Self {
        let bounds = |r: Rect| {
            [
                r.left().round() as i32,
                r.top().round() as i32,
                r.width().round() as i32,
                r.height().round() as i32,
            ]
        };
        Self {
            size: (0, 0),
            body: bounds(body.intersect(whole)),
            extra: Some(bounds(whole)),
        }
    }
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

/// One surface of a part, with all it takes to draw it.
struct View {
    screen: Screen,
    /// The screen it was asked for, or nothing to let the compositor choose.
    output: Option<wl_output::WlOutput>,
    // Declared before the surface, so that it goes first.
    gl: Option<Gl>,
    fractional: Option<scale::SurfaceScale>,
    layer: LayerSurface,
    /// What the compositor was last told of the part's shape.
    shape: Option<Shape>,
    islands: Vec<[i32; 4]>,
    ui: egui::Context,
    events: Vec<Event>,
    size: [u32; 2],
    scale: scale::Scale,
    /// Something has changed since the last frame.
    dirty: bool,
    /// The compositor has a frame of ours it has not shown yet.
    waiting: bool,
    /// When the interface asked to be drawn again, for its animations.
    repaint_at: Option<Instant>,
}

pub struct Host<A: App> {
    pub app: A,
    registry: RegistryState,
    outputs: OutputState,
    seats: SeatState,
    seat: Option<wl_seat::WlSeat>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    keyboard_seat: Option<wl_seat::WlSeat>,
    loop_handle: LoopHandle<'static, Host<A>>,

    // Declared before the connection, so that they go first.
    views: Vec<View>,
    connection: Connection,
    compositor: CompositorState,
    shell: LayerShell,
    scaling: Option<scale::Managers>,

    surface: Surface,
    /// Whether every screen gets a surface of its own.
    everywhere: bool,
    palette: Palette,
    font: Option<Vec<u8>>,
    keys: Keys,
    started: Instant,
    next_screen: Screen,
    done: bool,
}

/// The keys the interface acts on by name. The rest arrives as text.
fn key(keysym: Keysym, ctrl: bool) -> Option<Key> {
    Some(match keysym {
        Keysym::Return | Keysym::KP_Enter => Key::Enter,
        Keysym::Escape => Key::Escape,
        Keysym::BackSpace => Key::Backspace,
        Keysym::Delete => Key::Delete,
        Keysym::Tab | Keysym::ISO_Left_Tab => Key::Tab,
        Keysym::Left => Key::ArrowLeft,
        Keysym::Right => Key::ArrowRight,
        Keysym::Up => Key::ArrowUp,
        Keysym::Down => Key::ArrowDown,
        Keysym::_1 | Keysym::KP_1 if ctrl => Key::Num1,
        Keysym::_2 | Keysym::KP_2 if ctrl => Key::Num2,
        Keysym::_3 | Keysym::KP_3 if ctrl => Key::Num3,
        Keysym::_4 | Keysym::KP_4 if ctrl => Key::Num4,
        Keysym::Page_Up => Key::PageUp,
        Keysym::Page_Down => Key::PageDown,
        Keysym::Home => Key::Home,
        Keysym::End => Key::End,
        Keysym::F5 => Key::F5,
        Keysym::d | Keysym::D if ctrl => Key::D,
        Keysym::n | Keysym::N if ctrl => Key::N,
        Keysym::f | Keysym::F if ctrl => Key::F,
        Keysym::a | Keysym::A if ctrl => Key::A,
        Keysym::z | Keysym::Z if ctrl => Key::Z,
        Keysym::y | Keysym::Y if ctrl => Key::Y,
        _ => return None,
    })
}

/// What a key press writes, if it writes anything.
pub fn text(utf8: Option<String>, modifiers: Modifiers) -> Option<String> {
    utf8.filter(|text| {
        !modifiers.ctrl && !modifiers.alt && !text.is_empty() && !text.chars().any(char::is_control)
    })
}

impl View {
    fn pixels(&self) -> [u32; 2] {
        self.scale.pixels(self.size)
    }

    fn set_scale(&mut self, scale: scale::Scale) {
        if self.scale != scale {
            self.scale = scale;
            if let Some(gl) = &self.gl {
                gl.resize(self.pixels());
            }
            self.dirty = true;
        }
    }

    /// Whether there is a frame to draw and the compositor will take it.
    fn ready(&self) -> bool {
        self.dirty && !self.waiting && !self.size.contains(&0)
    }

    /// Tells the compositor when the part's size or the place it answers to has changed. It
    /// goes with the next frame.
    fn reshape(
        &mut self,
        shape: Option<Shape>,
        islands: &[[i32; 4]],
        compositor: &CompositorState,
    ) {
        let Some(shape) = shape else {
            return;
        };
        if self.shape == Some(shape) && self.islands == islands {
            return;
        }
        if self.shape.is_none_or(|told| told.size != shape.size) {
            self.layer.set_size(shape.size.0, shape.size.1);
        }
        match Region::new(compositor) {
            Ok(region) => {
                for [left, top, width, height] in [Some(shape.body), shape.extra]
                    .into_iter()
                    .flatten()
                    .chain(islands.iter().copied())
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
        self.islands.clear();
        self.islands.extend_from_slice(islands);
    }
}

impl<A: App> Host<A> {
    /// Asks for a new frame.
    pub fn redraw(&mut self) {
        for view in &mut self.views {
            view.dirty = true;
        }
    }

    fn tell_width(&mut self, screen: Screen, output: &wl_output::WlOutput) {
        let Some(info) = self.outputs.info(output) else {
            return;
        };
        let width = info.logical_size.map(|size| size.0).or_else(|| {
            let mode = info.modes.iter().find(|mode| mode.current)?;
            let (w, h) = mode.dimensions;
            use smithay_client_toolkit::reexports::client::protocol::wl_output::Transform;
            let rotated = matches!(
                info.transform,
                Transform::_90 | Transform::_270 | Transform::Flipped90 | Transform::Flipped270
            );
            Some((if rotated { h } else { w }) / info.scale_factor.max(1))
        });
        if let Some(width) = width.filter(|w| *w > 0) {
            self.app.available(screen, width as u32);
        }
    }

    /// Puts another surface of the part up, on `output` or wherever the compositor likes.
    fn add_view(&mut self, queue: &QueueHandle<Self>, output: Option<&wl_output::WlOutput>) {
        let screen = self.next_screen;
        self.next_screen += 1;
        let wayland_surface = self.compositor.create_surface(queue);
        let layer = self.shell.create_layer_surface(
            queue,
            wayland_surface,
            self.surface.layer,
            Some(self.surface.namespace),
            output,
        );
        let fractional = self
            .scaling
            .as_ref()
            .map(|managers| managers.create(layer.wl_surface(), queue, screen));
        layer.set_anchor(self.surface.anchor);
        self.app.turn_to(screen);
        if let Some(name) = output.and_then(|output| self.outputs.info(output)?.name) {
            self.app.placed(screen, &name);
        }
        if let Some(output) = output {
            self.tell_width(screen, output);
        }
        let [width, height] = self
            .app
            .shape()
            .map_or([self.surface.width, self.surface.height], |shape| {
                [shape.size.0, shape.size.1]
            });
        layer.set_size(width, height);
        layer.set_margin(0, 0, self.surface.margin_bottom, 0);
        layer.set_exclusive_zone(self.surface.exclusive_zone);
        layer.set_keyboard_interactivity(self.surface.keyboard);
        layer.commit();

        let ui = egui::Context::default();
        self.palette = theme::install(&ui, theme::mode(), self.font.clone());
        self.views.push(View {
            screen,
            output: output.cloned(),
            gl: None,
            fractional,
            layer,
            shape: None,
            islands: Vec::new(),
            ui,
            events: Vec::new(),
            size: [0, 0],
            scale: scale::Scale::integer(1),
            dirty: true,
            waiting: false,
            repaint_at: None,
        });
    }

    fn remove_view(&mut self, index: usize) {
        let view = self.views.remove(index);
        self.keys.leave(view.screen);
        self.app.forget(view.screen);
    }

    fn view_of(&self, surface: &wl_surface::WlSurface) -> Option<usize> {
        self.views
            .iter()
            .position(|view| view.layer.wl_surface() == surface)
    }

    fn blur(&mut self) {
        if let Some(screen) = self.keys.focus {
            self.keys.leave(screen);
            if let Some(view) = self.views.iter_mut().find(|view| view.screen == screen) {
                view.events.push(Event::WindowFocused(false));
                view.dirty = true;
            }
        }
    }

    fn pressed(&mut self, keyboard: &wl_keyboard::WlKeyboard, event: KeyEvent, repeat: bool) {
        if self.keyboard.as_ref() != Some(keyboard) {
            return;
        }
        let Some(screen) = self.keys.target(event.raw_code, repeat) else {
            return;
        };
        let Some(view) = self.views.iter_mut().find(|view| view.screen == screen) else {
            return;
        };
        let pressed = key(event.keysym, self.keys.modifiers.ctrl);
        let mut written = text(event.utf8, self.keys.modifiers);
        self.app.turn_to(view.screen);
        let consumed = self
            .app
            .typed(pressed, written.as_deref().unwrap_or_default());
        if !repeat {
            self.keys
                .record(event.raw_code, if consumed { None } else { pressed });
        }
        if consumed {
            // Not left lying about once whoever wanted it has it.
            written.zeroize();
            view.dirty = true;
            return;
        }
        if let Some(key) = pressed {
            view.events.push(Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat,
                modifiers: self.keys.modifiers,
            });
        }
        if let Some(text) = written {
            view.events.push(Event::Text(text));
        }
        view.dirty = true;
    }

    fn draw(&mut self, queue: &QueueHandle<Self>) {
        for index in 0..self.views.len() {
            self.draw_view(index, queue);
        }
    }

    fn draw_view(&mut self, index: usize, queue: &QueueHandle<Self>) {
        let Some(view) = self.views.get_mut(index) else {
            return;
        };
        if !view.ready() || view.gl.is_none() {
            return;
        }
        let size = view.pixels();
        view.dirty = false;

        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                vec2(view.size[0] as f32, view.size[1] as f32),
            )),
            time: Some(self.started.elapsed().as_secs_f64()),
            events: std::mem::take(&mut view.events),
            focused: self.keys.focus == Some(view.screen),
            ..RawInput::default()
        };
        input
            .viewports
            .entry(ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(view.scale.factor());

        let mut open = true;
        self.app.turn_to(view.screen);
        // Keyboard-only seats can also activate a selected window.
        let seat = self.seat.as_ref().or(self.keyboard_seat.as_ref());
        let (app, palette) = (&mut self.app, &self.palette);
        let frame = view.ui.run_ui(input, |ui| {
            open = app.ui(ui, palette, seat);
        });
        view.repaint_at = frame
            .viewport_output
            .get(&ViewportId::ROOT)
            .and_then(|port| Instant::now().checked_add(port.repaint_delay));
        self.done |= !open;
        view.reshape(self.app.shape(), self.app.islands(), &self.compositor);

        let surface = view.layer.wl_surface();
        surface.frame(queue, FrameCallbackData(surface.clone()));
        view.waiting = true;
        let Some(gl) = view.gl.as_mut() else {
            return;
        };
        if let Err(error) = gl.paint(&view.ui, size, frame) {
            tracing::error!(%error, "could not draw");
            self.done = true;
        }
    }
}

/// One subscription per client covers mode, motion, accents and icon themes.
fn follow_theme<A: App>(handle: &LoopHandle<'static, Host<A>>) -> Option<Watch> {
    let arguments = ["monitor", "org.gnome.desktop.interface"];
    let (watching, changes) = watch::mapped("gsettings", &arguments, |line| {
        if !theme::appearance_key(line) {
            return None;
        }
        let (key, _) = line.split_once(':')?;
        Some((
            key.trim() == "icon-theme",
            nodalix_accent::Tone::monitor_line(line),
        ))
    })?;
    let added = handle.insert_source(changes, |event, (), host: &mut Host<A>| {
        if let channel::Event::Msg((icons, tone)) = event {
            let changed = tone.is_some_and(|new| new != theme::accent());
            if let Some(new) = tone {
                theme::set_accent(new);
            }
            let mode = theme::mode();
            let variant_changed = A::APP_ICONS && theme::set_icon_mode(mode);
            if icons || changed || variant_changed {
                host.app.icons_changed();
            }
            for view in &host.views {
                crate::signs::invalidate(&view.ui);
                host.palette = theme::install(&view.ui, mode, None);
            }
            host.redraw();
        }
    });
    added
        .map_err(|error| tracing::warn!(%error, "the theme is not followed"))
        .ok()?;
    Some(watching)
}

fn follow_icons<A: App>(handle: &LoopHandle<'static, Host<A>>) -> Option<Watch> {
    let (watching, changes) = watch::mapped(
        "gsettings",
        &["monitor", nodalix_accent::icons::SCHEMA],
        |line| Some(line.to_owned()),
    )?;
    handle
        .insert_source(changes, |event, (), host: &mut Host<A>| {
            if let channel::Event::Msg(line) = event
                && theme::update_icons(&line)
            {
                host.app.icons_changed();
                host.redraw();
            }
        })
        .map_err(|error| tracing::warn!(%error, "icon preferences are not followed"))
        .ok()?;
    Some(watching)
}

/// Puts the part on the screen and runs it until it closes. `make` asks for whatever else the
/// part needs from the compositor.
pub fn run<A: App>(
    surface: Surface,
    make: impl FnOnce(&GlobalList, &QueueHandle<Host<A>>) -> A,
) -> Result<(), Box<dyn Error>> {
    serve(surface, false, make)
}

/// The same for a part that is on every screen, as the bar is, and follows them as they come
/// and go.
pub fn run_everywhere<A: App>(
    surface: Surface,
    make: impl FnOnce(&GlobalList, &QueueHandle<Host<A>>) -> A,
) -> Result<(), Box<dyn Error>> {
    serve(surface, true, make)
}

fn serve<A: App>(
    surface: Surface,
    everywhere: bool,
    make: impl FnOnce(&GlobalList, &QueueHandle<Host<A>>) -> A,
) -> Result<(), Box<dyn Error>> {
    let connection = Connection::connect_to_env()?;
    let (globals, queue) = registry_queue_init::<Host<A>>(&connection)?;
    let handle = queue.handle();

    let compositor = CompositorState::bind(&globals, &handle)?;
    let shell = LayerShell::bind(&globals, &handle)?;
    let mut app = make(&globals, &handle);
    let mut event_loop: EventLoop<'static, Host<A>> = EventLoop::try_new()?;
    app.watch(&event_loop.handle());
    let _theme = A::LASTS
        .then(|| follow_theme(&event_loop.handle()))
        .flatten();
    let font = theme::font();
    // Read here for a part that has no screen yet; each surface takes it again.
    theme::load_accent();
    let mode = theme::mode();
    let _icons = if A::APP_ICONS {
        let subscription = follow_icons(&event_loop.handle());
        theme::load_icons();
        theme::set_icon_mode(mode);
        subscription
    } else {
        None
    };
    let palette = theme::install(&egui::Context::default(), mode, None);
    let mut host = Host {
        app,
        registry: RegistryState::new(&globals),
        outputs: OutputState::new(&globals, &handle),
        seats: SeatState::new(&globals, &handle),
        seat: None,
        pointer: None,
        keyboard: None,
        keyboard_seat: None,
        loop_handle: event_loop.handle(),
        views: Vec::new(),
        connection: connection.clone(),
        compositor,
        shell,
        scaling: scale::Managers::bind(&globals, &handle),
        surface,
        everywhere,
        palette,
        font,
        keys: Keys::default(),
        started: Instant::now(),
        next_screen: 0,
        done: false,
    };
    // On every screen, the surfaces come up as the screens are announced.
    if !everywhere {
        host.add_view(&handle, None);
    }
    WaylandSource::new(connection, queue).insert(event_loop.handle())?;

    while !host.done {
        let change = host
            .app
            .next_change()
            .and_then(|wait| Instant::now().checked_add(wait));
        let deadline = host
            .views
            .iter()
            .filter_map(|view| view.repaint_at)
            .chain(change)
            .min();
        let wait = if host.views.iter().any(View::ready) {
            Some(Duration::ZERO)
        } else {
            deadline.map(|at| at.saturating_duration_since(Instant::now()))
        };
        event_loop.dispatch(wait, &mut host)?;
        let now = Instant::now();
        if change.is_some_and(|at| at <= now) {
            host.redraw();
        }
        for view in &mut host.views {
            if view.repaint_at.is_some_and(|at| at <= now) {
                view.repaint_at = None;
                view.dirty = true;
            }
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
        let Some(view) = self.view_of(surface).map(|index| &mut self.views[index]) else {
            return;
        };
        if view.fractional.is_none() {
            surface.set_buffer_scale(factor.max(1));
            view.set_scale(scale::Scale::integer(factor));
        }
    }

    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_surface::WlSurface,
        _: wl_output::Transform,
    ) {
    }

    fn frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        _: u32,
    ) {
        if let Some(index) = self.view_of(surface) {
            self.views[index].waiting = false;
        }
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
    fn closed(&mut self, _: &Connection, _: &QueueHandle<Self>, layer: &LayerSurface) {
        if let Some(index) = self.view_of(layer.wl_surface()) {
            self.remove_view(index);
        }
        self.done |= !self.everywhere;
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _: u32,
    ) {
        let Some(index) = self.view_of(layer.wl_surface()) else {
            return;
        };
        let view = &mut self.views[index];
        view.size = [configure.new_size.0, configure.new_size.1];
        if let Some(fractional) = &view.fractional {
            fractional.destination(view.size);
        }
        view.dirty = true;
        if let Some(gl) = &view.gl {
            gl.resize(view.pixels());
            return;
        }
        match Gl::new(&self.connection, layer.wl_surface(), view.pixels()) {
            Ok(gl) => view.gl = Some(gl),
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
                Box::new(|host: &mut Self, keyboard, event| host.pressed(keyboard, event, true)),
            );
            self.keyboard = repeat.ok();
            self.keyboard_seat = self.keyboard.as_ref().map(|_| seat);
        }
    }

    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Pointer
            && self.seat.as_ref() == Some(&seat)
            && let Some(pointer) = self.pointer.take()
        {
            self.seat = None;
            pointer.release();
            for view in &mut self.views {
                view.events.push(Event::PointerGone);
                view.dirty = true;
            }
        }
        if capability == Capability::Keyboard
            && self.keyboard_seat.as_ref() == Some(&seat)
            && let Some(keyboard) = self.keyboard.take()
        {
            self.keyboard_seat = None;
            self.blur();
            keyboard.release();
        }
    }

    fn remove_seat(&mut self, conn: &Connection, queue: &QueueHandle<Self>, seat: wl_seat::WlSeat) {
        self.remove_capability(conn, queue, seat.clone(), Capability::Keyboard);
        self.remove_capability(conn, queue, seat, Capability::Pointer);
    }
}

impl<A: App> KeyboardHandler for Host<A> {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        keyboard: &wl_keyboard::WlKeyboard,
        surface: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
        if self.keyboard.as_ref() == Some(keyboard)
            && let Some(index) = self.view_of(surface)
        {
            self.blur();
            let view = &mut self.views[index];
            self.keys.enter(view.screen);
            view.events.push(Event::WindowFocused(true));
            view.dirty = true;
        }
    }

    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        keyboard: &wl_keyboard::WlKeyboard,
        surface: &wl_surface::WlSurface,
        _: u32,
    ) {
        if self.keyboard.as_ref() == Some(keyboard)
            && let Some(index) = self.view_of(surface)
            && self.keys.focus == Some(self.views[index].screen)
        {
            self.blur();
        }
    }

    fn press_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        keyboard: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.pressed(keyboard, event, false);
    }

    fn repeat_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        keyboard: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        self.pressed(keyboard, event, true);
    }

    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        keyboard: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        if self.keyboard.as_ref() == Some(keyboard)
            && let Some((screen, release)) = self.keys.release(event.raw_code)
            && let Some(view) = self.views.iter_mut().find(|view| view.screen == screen)
        {
            view.events.push(release);
            view.dirty = true;
        }
    }

    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        keyboard: &wl_keyboard::WlKeyboard,
        _: u32,
        held: Held,
        _: RawModifiers,
        _: u32,
    ) {
        if self.keyboard.as_ref() != Some(keyboard) || self.keys.focus.is_none() {
            return;
        }
        self.keys.modifiers = Modifiers {
            alt: held.alt,
            ctrl: held.ctrl,
            shift: held.shift,
            mac_cmd: false,
            command: held.ctrl,
        };
        if let Some(view) = self
            .views
            .iter_mut()
            .find(|view| Some(view.screen) == self.keys.focus)
        {
            view.events
                .push(Event::ModifiersChanged(self.keys.modifiers));
            view.dirty = true;
        }
    }
}

/// Wayland may deliver all three measures for a single physical turn. Use
/// one measure only. Fractional notches retain their sign and precision.
fn vertical_scroll(
    scroll: AxisScroll,
    source: Option<wl_pointer::AxisSource>,
    step: Option<f32>,
) -> f32 {
    let raw = -scroll.absolute as f32;
    let Some(points) = step else { return raw };
    if matches!(
        source,
        Some(wl_pointer::AxisSource::Finger | wl_pointer::AxisSource::Continuous)
    ) {
        return raw;
    }
    if scroll.value120 != 0 {
        return -(scroll.value120 as f32) * points / 120.;
    }
    if scroll.discrete != 0 {
        return -(scroll.discrete as f32) * points;
    }
    if matches!(
        source,
        Some(wl_pointer::AxisSource::Wheel | wl_pointer::AxisSource::WheelTilt)
    ) {
        return raw * (points / 15.);
    }
    raw
}

#[test]
fn wheel_notches_are_not_pixels_and_fingers_are_not_notches() {
    use wl_pointer::AxisSource::*;
    let mut axis = AxisScroll {
        absolute: 15.,
        discrete: 1,
        value120: 120,
        ..Default::default()
    };
    assert_eq!(vertical_scroll(axis, Some(Wheel), Some(120.)), -120.);
    assert_eq!(vertical_scroll(axis, None, Some(120.)), -120.);
    assert_eq!(vertical_scroll(axis, Some(Wheel), None), -15.);
    assert_eq!(vertical_scroll(axis, Some(Finger), Some(120.)), -15.);
    axis.value120 = -30;
    assert_eq!(vertical_scroll(axis, Some(Wheel), Some(120.)), 30.);
    axis.value120 = 0;
    axis.discrete = 2;
    assert_eq!(vertical_scroll(axis, Some(Wheel), Some(120.)), -240.);
    axis.discrete = 0;
    assert_eq!(vertical_scroll(axis, Some(Wheel), Some(120.)), -120.);
    assert_eq!(vertical_scroll(axis, None, Some(120.)), -15.);
    assert_eq!(
        vertical_scroll(AxisScroll::default(), Some(Wheel), Some(120.)),
        0.
    );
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
            let Some(index) = self.view_of(&event.surface) else {
                continue;
            };
            let view = &mut self.views[index];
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
                modifiers: self.keys.modifiers,
            };
            match event.kind {
                PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                    view.events.push(Event::PointerMoved(at));
                }
                PointerEventKind::Leave { .. } => view.events.push(Event::PointerGone),
                PointerEventKind::Press { button: code, .. } => {
                    let Some(pressed) = pressed_button(code) else {
                        continue;
                    };
                    view.events.push(button(pressed, true));
                }
                PointerEventKind::Release { button: code, .. } => {
                    let Some(released) = pressed_button(code) else {
                        continue;
                    };
                    view.events.push(button(released, false));
                }
                PointerEventKind::Axis {
                    horizontal,
                    vertical,
                    source,
                    ..
                } => view.events.push(Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta: vec2(
                        -horizontal.absolute as f32,
                        vertical_scroll(
                            vertical,
                            source,
                            if self.keys.modifiers.is_none() {
                                self.app.wheel_step()
                            } else {
                                None
                            },
                        ),
                    ),
                    modifiers: self.keys.modifiers,
                    phase: TouchPhase::Move,
                    source: MouseWheelSource::Unknown,
                }),
            }
            view.dirty = true;
        }
    }
}

impl<A: App> OutputHandler for Host<A> {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }

    fn new_output(
        &mut self,
        _: &Connection,
        queue: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        if self.everywhere
            && !self
                .views
                .iter()
                .any(|view| view.output.as_ref() == Some(&output))
        {
            self.add_view(queue, Some(&output));
        }
    }

    fn update_output(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        if let Some(index) = self
            .views
            .iter()
            .position(|v| v.output.as_ref() == Some(&output))
        {
            self.tell_width(self.views[index].screen, &output);
            self.views[index].dirty = true;
        }
    }

    fn output_destroyed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        while let Some(index) = self
            .views
            .iter()
            .position(|view| view.output.as_ref() == Some(&output))
        {
            self.remove_view(index);
        }
    }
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
    fn layout_shortcuts_reach_the_launcher_over_wayland() {
        assert_eq!(key(Keysym::ISO_Left_Tab, false), Some(Key::Tab));
        assert_eq!(key(Keysym::D, true), Some(Key::D));
        assert_eq!(key(Keysym::d, false), None);
        assert_eq!(key(Keysym::_1, false), None);
        assert_eq!(key(Keysym::_2, false), None);
        assert_eq!(key(Keysym::_1, true), Some(Key::Num1));
        assert_eq!(key(Keysym::_2, true), Some(Key::Num2));
        assert_eq!(key(Keysym::KP_2, true), Some(Key::Num2));
        for four in [Keysym::_4, Keysym::KP_4] {
            assert_eq!(key(four, true), Some(Key::Num4));
            assert_eq!(key(four, false), None);
        }
        for three in [Keysym::_3, Keysym::KP_3] {
            assert_eq!(key(three, true), Some(Key::Num3));
            assert_eq!(key(three, false), None);
        }
        assert_eq!(key(Keysym::Page_Down, true), Some(Key::PageDown));
    }

    #[test]
    fn clock_shortcuts_do_not_steal_plain_text() {
        assert_eq!(key(Keysym::F5, false), Some(Key::F5));
        for (letters, expected) in [
            ([Keysym::n, Keysym::N], Key::N),
            ([Keysym::f, Keysym::F], Key::F),
            ([Keysym::a, Keysym::A], Key::A),
            ([Keysym::z, Keysym::Z], Key::Z),
            ([Keysym::y, Keysym::Y], Key::Y),
        ] {
            for letter in letters {
                assert_eq!(key(letter, true), Some(expected));
                assert_eq!(key(letter, false), None);
            }
        }
        let held = Modifiers::CTRL | Modifiers::COMMAND;
        assert_eq!(text(Some("n".into()), held), None);
        assert_eq!(
            text(Some("n".into()), Modifiers::NONE).as_deref(),
            Some("n")
        );
    }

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
