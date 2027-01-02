// SPDX-License-Identifier: GPL-3.0-or-later
//! The lock screen, over ext-session-lock: one surface on every screen. The compositor keeps
//! them over everything until the password is right, also if this program fails.

mod auth;
mod view;

use std::{error::Error, io::Write, sync::mpsc, thread, time::Duration};

use chrono::{Local, Timelike};
use nodalia_theme::Palette;
use nodalix_shell::{
    dates,
    gl::Gl,
    host,
    secret::Entry,
    theme,
    toolkit::{
        compositor::{CompositorHandler, CompositorState, FrameCallbackData},
        delegate_registry,
        output::{OutputHandler, OutputState},
        reexports::{
            calloop::{
                EventLoop, LoopHandle,
                channel::{Event, channel},
            },
            calloop_wayland_source::WaylandSource,
            client::{
                Connection, QueueHandle,
                globals::registry_queue_init,
                protocol::{wl_keyboard, wl_output, wl_seat, wl_surface},
            },
        },
        registry::{ProvidesRegistryState, RegistryState},
        registry_handlers,
        seat::{
            Capability, SeatHandler, SeatState,
            keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers},
        },
        session_lock::{
            SessionLock, SessionLockHandler, SessionLockState, SessionLockSurface,
            SessionLockSurfaceConfigure,
        },
    },
};
use zeroize::Zeroizing;

/// One screen's surface.
struct Screen {
    output: wl_output::WlOutput,
    ui: egui::Context,
    // Declared before the surface, so that it goes first.
    gl: Option<Gl>,
    surface: SessionLockSurface,
    size: [u32; 2],
    scale: u32,
    dirty: bool,
    /// The compositor has a picture of ours it has not shown yet.
    waiting: bool,
}

struct Locker {
    registry: RegistryState,
    outputs: OutputState,
    seats: SeatState,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    loop_handle: LoopHandle<'static, Locker>,
    compositor: CompositorState,
    connection: Connection,
    lock: SessionLock,
    screens: Vec<Screen>,
    palette: Palette,
    name: String,
    style: nodalix_shell::spaces::Lock,
    details: String,
    entry: Entry,
    caps: bool,
    held: Modifiers,
    ask: mpsc::Sender<Zeroizing<String>>,
    done: bool,
}

impl Locker {
    fn redraw(&mut self) {
        for screen in &mut self.screens {
            screen.dirty = true;
        }
    }

    fn cover(&mut self, output: wl_output::WlOutput, queue: &QueueHandle<Self>) {
        if self.screens.iter().any(|screen| screen.output == output) {
            return;
        }
        let surface = self.compositor.create_surface(queue);
        let surface = self.lock.create_lock_surface(surface, &output, queue);
        let ui = egui::Context::default();
        theme::install(&ui, theme::mode(), theme::font());
        self.screens.push(Screen {
            output,
            ui,
            gl: None,
            surface,
            size: [0, 0],
            scale: 1,
            dirty: true,
            waiting: false,
        });
    }

    fn pressed(&mut self, event: KeyEvent) {
        match event.keysym {
            Keysym::Return | Keysym::KP_Enter => {
                if let Some(password) = self.entry.submit()
                    && self.ask.send(password).is_err()
                {
                    tracing::error!("nothing can check the password");
                    self.entry.refused();
                }
            }
            Keysym::BackSpace => self.entry.erase(),
            Keysym::Escape => self.entry.clear(),
            Keysym::u if self.held.ctrl => self.entry.clear(),
            _ => {
                let modifiers = egui::Modifiers {
                    ctrl: self.held.ctrl,
                    alt: self.held.alt,
                    ..egui::Modifiers::NONE
                };
                if let Some(text) = host::text(event.utf8, modifiers) {
                    self.entry.write(&Zeroizing::new(text));
                }
            }
        }
        self.redraw();
    }

    fn draw(&mut self, queue: &QueueHandle<Self>) {
        let now = Local::now().naive_local();
        let time = format!("{:02}:{:02}", now.hour(), now.minute());
        let day = dates::day_name(now.date());
        for screen in &mut self.screens {
            if !screen.dirty || screen.waiting || screen.size.contains(&0) {
                continue;
            }
            let Some(gl) = screen.gl.as_mut() else {
                continue;
            };
            screen.dirty = false;
            let pixels = [screen.size[0] * screen.scale, screen.size[1] * screen.scale];
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(screen.size[0] as f32, screen.size[1] as f32),
                )),
                ..egui::RawInput::default()
            };
            input
                .viewports
                .entry(egui::ViewportId::ROOT)
                .or_default()
                .native_pixels_per_point = Some(screen.scale as f32);
            let picture = view::Picture {
                style: &self.style,
                details: &self.details,
                time: &time,
                day: &day,
                name: &self.name,
                length: self.entry.length(),
                checking: self.entry.checking,
                wrong: self.entry.wrong,
                caps: self.caps,
            };
            let frame = screen
                .ui
                .run_ui(input, |ui| view::draw(ui, &self.palette, &picture));
            let surface = screen.surface.wl_surface();
            surface.frame(queue, FrameCallbackData(surface.clone()));
            screen.waiting = true;
            if let Err(error) = gl.paint(&screen.ui, pixels, frame) {
                tracing::error!(%error, "could not draw");
            }
        }
    }
}

// A lock cannot execute user-provided commands. The panel publishes just a
// short, expiring temperature and description, without coordinates or city.
fn details(style: &nodalix_shell::spaces::Lock) -> String {
    use nodalix_shell::{battery, spaces};
    let mut fields = Vec::new();
    if style.weather
        && let Some(file) = spaces::directory().map(|dir| dir.join("lock-weather"))
        && let Ok(meta) = file.symlink_metadata()
        && meta.is_file()
        && meta.len() <= 1024
        && let Some(age) = meta.modified().ok().and_then(|time| time.elapsed().ok())
        && age < Duration::from_secs(3600)
        && let Ok(raw) = std::fs::read_to_string(file)
        && !raw.trim().is_empty()
    {
        fields.push(
            raw.chars()
                .filter(|c| !c.is_control())
                .take(26)
                .collect::<String>(),
        );
    }
    if style.battery
        && let Some((level, charging)) = battery::battery(std::path::Path::new(battery::SUPPLIES))
    {
        fields.push(format!(
            "{} {level} %",
            if charging { "Cargando" } else { "Batería" }
        ));
    }
    if style.utc {
        fields.push(chrono::Utc::now().format("%H:%M UTC").to_string());
    }
    fields.join("    ·    ")
}

/// How long until the clock says another minute.
fn until_next_minute() -> Duration {
    let second = Local::now().second();
    Duration::from_secs(u64::from(60 - second.min(59)))
}

fn main() -> Result<(), Box<dyn Error>> {
    let filter =
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    // Its standard output only says that the screen is covered.
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .init();

    theme::load_accent();
    let (account, name) = auth::person().ok_or("could not tell who this is")?;
    let connection = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<Locker>(&connection)?;
    let handle = queue.handle();
    let compositor = CompositorState::bind(&globals, &handle)?;
    let lock = SessionLockState::new(&globals, &handle).lock(&handle)?;

    let mut event_loop: EventLoop<'static, Locker> = EventLoop::try_new()?;
    let (ask, asked) = mpsc::channel::<Zeroizing<String>>();
    let (answer, answers) = channel();
    thread::spawn(move || {
        for password in asked {
            let right = auth::check(&account, &password)
                .map_err(|error| tracing::info!(%error, "the password was refused"))
                .is_ok();
            // Nobody is left to tell once the screen is unlocked.
            let _ = answer.send(right);
        }
    });
    event_loop
        .handle()
        .insert_source(answers, |event, (), locker: &mut Locker| {
            if let Event::Msg(right) = event {
                if right {
                    locker.lock.unlock();
                    locker.done = true;
                } else {
                    locker.entry.refused();
                    locker.redraw();
                }
            }
        })
        .map_err(|error| error.error)?;

    let mut locker = Locker {
        registry: RegistryState::new(&globals),
        outputs: OutputState::new(&globals, &handle),
        seats: SeatState::new(&globals, &handle),
        keyboard: None,
        loop_handle: event_loop.handle(),
        compositor,
        connection: connection.clone(),
        lock,
        screens: Vec::new(),
        palette: theme::mode().palette_with(theme::accent().token()),
        name,
        style: nodalix_shell::spaces::Book::load().unwrap_or_default().lock,
        details: String::new(),
        entry: Entry::default(),
        caps: false,
        held: Modifiers::default(),
        ask,
        done: false,
    };
    locker.details = details(&locker.style);
    // Hears of the screens, then puts a surface on each.
    queue.roundtrip(&mut locker)?;
    let outputs: Vec<_> = locker.outputs.outputs().collect();
    for output in outputs {
        locker.cover(output, &handle);
    }
    WaylandSource::new(connection.clone(), queue).insert(event_loop.handle())?;

    let mut minute = Local::now().minute();
    while !locker.done {
        let ready = locker
            .screens
            .iter()
            .any(|s| s.dirty && !s.waiting && !s.size.contains(&0) && s.gl.is_some());
        let wait = if ready {
            Duration::ZERO
        } else {
            until_next_minute()
        };
        event_loop.dispatch(Some(wait), &mut locker)?;
        if Local::now().minute() != minute {
            locker.details = details(&locker.style);
            minute = Local::now().minute();
            locker.redraw();
        }
        locker.draw(&handle);
    }
    // The compositor must hear of the unlocking before this program goes.
    connection.roundtrip()?;
    Ok(())
}

impl SessionLockHandler for Locker {
    fn locked(&mut self, _: &Connection, _: &QueueHandle<Self>, _: SessionLock) {
        tracing::info!("the screen is locked");
        // Whoever started the lock may be waiting to hear it, as before sleeping.
        let mut said = std::io::stdout();
        let _ = said
            .write_all(nodalix_shell::locking::READY)
            .and_then(|()| said.flush());
    }

    fn finished(&mut self, _: &Connection, _: &QueueHandle<Self>, _: SessionLock) {
        tracing::warn!("the screen was not given to this lock");
        self.done = true;
    }

    fn configure(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: SessionLockSurface,
        configure: SessionLockSurfaceConfigure,
        _: u32,
    ) {
        let connection = self.connection.clone();
        let Some(screen) = self
            .screens
            .iter_mut()
            .find(|screen| screen.surface.wl_surface() == surface.wl_surface())
        else {
            return;
        };
        screen.size = [configure.new_size.0, configure.new_size.1];
        screen.dirty = true;
        let pixels = [screen.size[0] * screen.scale, screen.size[1] * screen.scale];
        if let Some(gl) = &screen.gl {
            gl.resize(pixels);
            return;
        }
        match Gl::new(&connection, surface.wl_surface(), pixels) {
            Ok(gl) => screen.gl = Some(gl),
            Err(error) => tracing::error!(%error, "could not start drawing"),
        }
    }
}

impl CompositorHandler for Locker {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        surface: &wl_surface::WlSurface,
        factor: i32,
    ) {
        for screen in &mut self.screens {
            if screen.surface.wl_surface() == surface {
                screen.scale = u32::try_from(factor).unwrap_or(1).max(1);
                surface.set_buffer_scale(factor.max(1));
                if let Some(gl) = &screen.gl {
                    gl.resize([screen.size[0] * screen.scale, screen.size[1] * screen.scale]);
                }
                screen.dirty = true;
            }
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
        for screen in &mut self.screens {
            if screen.surface.wl_surface() == surface {
                screen.waiting = false;
            }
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

impl SeatHandler for Locker {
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
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            let keyboard = self.seats.get_keyboard_with_repeat(
                queue,
                &seat,
                None,
                self.loop_handle.clone(),
                Box::new(|locker: &mut Self, _, event| locker.pressed(event)),
            );
            self.keyboard = keyboard.ok();
        }
    }

    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        capability: Capability,
    ) {
        if capability == Capability::Keyboard
            && let Some(keyboard) = self.keyboard.take()
        {
            keyboard.release();
        }
    }

    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl KeyboardHandler for Locker {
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
    }

    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
    ) {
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
        held: Modifiers,
        _: RawModifiers,
        _: u32,
    ) {
        self.held = held;
        if self.caps != held.caps_lock {
            self.caps = held.caps_lock;
            self.redraw();
        }
    }
}

impl OutputHandler for Locker {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }

    fn new_output(
        &mut self,
        _: &Connection,
        queue: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        self.cover(output, queue);
    }

    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

    fn output_destroyed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        output: wl_output::WlOutput,
    ) {
        self.screens.retain(|screen| screen.output != output);
    }
}

impl ProvidesRegistryState for Locker {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }

    registry_handlers![OutputState, SeatState];
}

delegate_registry!(Locker);
nodalix_shell::toolkit::delegate_dispatch2!(Locker);
