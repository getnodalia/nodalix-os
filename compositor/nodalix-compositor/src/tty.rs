// SPDX-License-Identifier: GPL-3.0-or-later
//! The engine on the real screens: DRM to draw, libinput to read, libseat to be allowed both.
//!
//! One graphics card draws, and the screens wired to it are the ones used.

mod pointer;
use std::{
    fmt::Write,
    path::PathBuf,
    time::{Duration, Instant},
};

use smithay::{
    backend::{
        allocator::{
            Format, Fourcc, Modifier as DrmModifier,
            gbm::{GbmAllocator, GbmBufferFlags, GbmDevice},
        },
        drm::{
            DrmDevice, DrmDeviceFd, DrmEvent, DrmNode, NodeType,
            compositor::{FrameFlags, PrimaryPlaneElement},
            exporter::gbm::GbmFramebufferExporter,
            output::{DrmOutput, DrmOutputManager, DrmOutputRenderElements},
        },
        egl::{EGLContext, EGLDisplay},
        input::InputEvent,
        libinput::{LibinputInputBackend, LibinputSessionInterface},
        renderer::{ImportDma, gles::GlesRenderer},
        session::{Event as SessionEvent, Session as _, libseat::LibSeatSession},
        udev::{UdevBackend, UdevEvent, all_gpus, primary_gpu},
    },
    desktop::{Window, layer_map_for_output},
    output::{Mode, Output, PhysicalProperties, Scale},
    reexports::{
        calloop::{
            EventLoop, Interest, LoopHandle, Mode as Trigger, PostAction,
            generic::Generic,
            timer::{TimeoutAction, Timer},
        },
        drm::control::{Mode as DrmMode, ModeFlags, ModeTypeFlags, connector, crtc},
        input::{Device as InputDevice, Libinput},
        rustix::fs::OFlags,
        wayland_server::backend::GlobalId,
    },
    utils::{DeviceFd, Rectangle, Transform},
};
use smithay_drm_extras::drm_scanner::{DrmScanEvent, DrmScanner};

use crate::{
    State,
    binds::Modifier,
    buffers,
    cursor::Cursors,
    dock,
    pace::Pace,
    render::{BACKGROUND, Frame},
    screens::{
        self, Bounds, Desktop, Profile, Route, Timing,
        live::{self, Previous, Step, Trial},
        modes::{self, Change, Proof},
    },
    state::Backend,
    windows,
};

type Manager = DrmOutputManager<
    GbmAllocator<DrmDeviceFd>,
    GbmFramebufferExporter<DrmDeviceFd>,
    (),
    DrmDeviceFd,
>;
type Picture =
    DrmOutput<GbmAllocator<DrmDeviceFd>, GbmFramebufferExporter<DrmDeviceFd>, (), DrmDeviceFd>;

/// 8 bits a colour, which every screen takes.
const FORMATS: [Fourcc; 2] = [Fourcc::Argb8888, Fourcc::Abgr8888];

fn timing(mode: DrmMode) -> Timing {
    let mode = Mode::from(mode);
    Timing {
        width: mode.size.w,
        height: mode.size.h,
        refresh: mode.refresh,
    }
}

struct Screen {
    port: String,
    width_mm: u32,
    timings: Vec<DrmMode>,
    active: Timing,
    proof: Proof,
    crtc: crtc::Handle,
    connector: connector::Handle,
    output: Output,
    global: GlobalId,
    /// None while the only screen there was is unplugged: its place is kept for the next one.
    picture: Option<Picture>,
    pace: Pace,
    /// Turned off because nobody is there.
    off: bool,
}

impl Screen {
    fn automatic(&self, width: i32) -> f64 {
        let chosen = std::env::var("NODALIX_SCALE").ok();
        scale_for(width, self.width_mm, chosen.as_deref())
    }

    fn catalog(&self, text: &mut String) {
        if self.picture.is_none() {
            return;
        }
        let preferred = timing(self.timings[0]);
        let _ = write!(text, "{} {preferred} {}", self.port, self.active);
        for &raw in &self.timings {
            let item = timing(raw);
            let _ = write!(text, " {item}:{}", self.automatic(item.width));
        }
        text.push('\n');
    }

    fn set_mode(&mut self, next: Timing, preview: bool) -> bool {
        let Some(picture) = &self.picture else {
            return false;
        };
        let Some(&raw) = self.timings.iter().find(|&&mode| timing(mode) == next) else {
            return false;
        };
        if let Err(error) = picture.with_compositor(|c| c.use_mode(raw)) {
            tracing::warn!(port = self.port, %next, %error, "screen rejected a mode");
            return false;
        }
        self.active = next;
        self.proof = if preview {
            Proof::AwaitDraw
        } else {
            Proof::Ready
        };
        picture.reset_buffers();
        self.pace.want();
        true
    }

    fn publish_mode(&self, profile: &Profile) {
        let mode = Mode {
            size: (self.active.width, self.active.height).into(),
            refresh: self.active.refresh,
        };
        let scale = profile
            .scale(&self.port)
            .unwrap_or_else(|| self.automatic(self.active.width));
        let resized = self.output.current_mode() != Some(mode);
        let scaled = self.output.current_scale().fractional_scale() != scale;
        if resized || scaled {
            self.output.change_current_state(
                resized.then_some(mode),
                None,
                Some(Scale::Fractional(scale)),
                None,
            );
            if let Some(picture) = &self.picture {
                picture.reset_buffers();
            }
        }
    }

    fn switch(&mut self, on: bool) {
        let Some(picture) = &self.picture else {
            return;
        };
        let off = !on;
        if self.off == off {
            return;
        }
        if on {
            picture.reset_buffers();
            // Whatever was being waited for never came while it was dark.
            self.pace = Pace::default();
            self.pace.want();
        } else if let Err(error) = picture.with_compositor(|compositor| compositor.clear()) {
            tracing::warn!(%error, "could not turn a screen off");
            return;
        }
        self.off = off;
    }
}

/// Formats with the layouts each may have, as programs are told them.
fn by_format(formats: impl IntoIterator<Item = Format>) -> Vec<(Fourcc, Vec<DrmModifier>)> {
    let mut known: Vec<(Fourcc, Vec<DrmModifier>)> = Vec::new();
    for format in formats {
        match known.iter_mut().find(|(code, _)| *code == format.code) {
            Some((_, layouts)) => layouts.push(format.modifier),
            None => known.push((format.code, vec![format.modifier])),
        }
    }
    known
}

pub struct Session {
    session: LibSeatSession,
    pub renderer: GlesRenderer,
    manager: Manager,
    scanner: DrmScanner,
    profile: Profile,
    trial: Option<Trial>,
    watchers: live::Watchers,
    sequence: u64,
    /// Profile order first, then unlisted connectors in arrival order.
    screens: Vec<Screen>,
    cursors: Cursors,
    handle: LoopHandle<'static, State>,
    /// False while another console has the screens.
    active: bool,
    flags: FrameFlags,
}

impl Session {
    pub fn configure_cursor(&self, command: &mut std::process::Command) {
        self.cursors.configure(command);
    }

    fn prepare_modes(&mut self, profile: &Profile, restore: Option<&Previous>) -> bool {
        if restore.is_none() {
            for (port, mode) in &profile.timings {
                if self.profile.timings.get(port) != Some(mode)
                    && !self
                        .screens
                        .iter()
                        .any(|s| s.port == *port && s.picture.is_some())
                {
                    return false;
                }
            }
        }
        let mut changes = Vec::new();
        for (index, screen) in self.screens.iter().enumerate() {
            let next = match restore {
                Some(old) => old
                    .actual
                    .get(&screen.port)
                    .copied()
                    .unwrap_or(screen.active),
                None => {
                    let Some(next) = modes::target(
                        screen.active,
                        timing(screen.timings[0]),
                        self.profile.timings.get(&screen.port).copied(),
                        profile.timings.get(&screen.port).copied(),
                        |t| screen.timings.iter().any(|&item| timing(item) == t),
                    ) else {
                        return false;
                    };
                    next
                }
            };
            if screen.active == next {
                continue;
            }
            if restore.is_none() && (screen.off || screen.picture.is_none()) {
                return false;
            }
            changes.push(Change {
                index,
                before: screen.active,
                after: next,
            });
        }
        modes::stage(&mut changes, restore.is_some(), |i, next| {
            self.screens[i].set_mode(next, restore.is_none())
        })
    }

    pub fn queue_redraw(&mut self) {
        for screen in &mut self.screens {
            screen.pace.want();
        }
    }

    pub fn change_console(&mut self, console: i32) {
        if let Err(error) = self.session.change_vt(console) {
            tracing::warn!(%error, console, "could not change console");
        }
    }
}

/// How much to enlarge a screen: `NODALIX_SCALE`, or a guess from its dots per inch.
fn scale_for(width_px: i32, width_mm: u32, chosen: Option<&str>) -> f64 {
    if let Some(scale) = chosen.and_then(screens::valid_scale) {
        return scale;
    }
    // Some televisions and projectors report nonsense sizes.
    if width_mm < 100 {
        return 1.0;
    }
    let dots_per_inch = f64::from(width_px) / (f64::from(width_mm) / 25.4);
    if dots_per_inch >= 192.0 {
        2.0
    } else if dots_per_inch >= 144.0 {
        1.5
    } else {
        1.0
    }
}

fn configure(device: &mut InputDevice) {
    // Touchpads, as the desktop sets them up: tap to click and natural scrolling.
    if device.config_tap_finger_count() == 0 {
        return;
    }
    if let Err(error) = device.config_tap_set_enabled(true) {
        tracing::debug!(?error, "no tap to click");
    }
    if device.config_scroll_has_natural_scroll()
        && let Err(error) = device.config_scroll_set_natural_scroll_enabled(true)
    {
        tracing::debug!(?error, "no natural scrolling");
    }
}

fn graphics_card(seat: &str) -> Result<PathBuf, Box<dyn std::error::Error>> {
    if let Some(path) = std::env::var_os("NODALIX_DRM_DEVICE") {
        return Ok(path.into());
    }
    if let Some(path) = primary_gpu(seat)? {
        return Ok(path);
    }
    all_gpus(seat)?
        .into_iter()
        .next()
        .ok_or_else(|| "no graphics card found".into())
}

pub fn init(
    event_loop: &mut EventLoop<'static, State>,
    state: &mut State,
) -> Result<(), Box<dyn std::error::Error>> {
    let (mut session, session_events) = LibSeatSession::new().map_err(|error| {
        format!("could not take the screens ({error}); start it from a text console")
    })?;
    let seat = session.seat();
    let path = graphics_card(&seat)?;
    let node = DrmNode::from_path(&path)?;
    let fd = session.open(
        &path,
        OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK,
    )?;
    let fd = DrmDeviceFd::new(DeviceFd::from(fd));
    let (drm, drm_events) = DrmDevice::new(fd.clone(), true)?;
    let gbm = GbmDevice::new(fd)?;
    // SAFETY: the display and its context live as long as the renderer that owns them.
    let egl = unsafe { EGLDisplay::new(gbm.clone()) }?;
    let context = EGLContext::new(&egl)?;
    // SAFETY: the context was just made and is used from this thread only.
    let renderer = unsafe { GlesRenderer::new(context) }?;
    let render_formats = renderer.egl_context().dmabuf_render_formats().clone();
    let manager = Manager::new(
        drm,
        GbmAllocator::new(
            gbm.clone(),
            GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT,
        ),
        GbmFramebufferExporter::new(gbm.clone(), Some(node).into()),
        Some(gbm),
        FORMATS,
        render_formats,
    );
    tracing::info!(card = %path.display(), "drawing on the real screens");

    // Screens can be shared through pictures kept on the card.
    let card = node
        .node_with_type(NodeType::Render)
        .and_then(Result::ok)
        .map(|node| {
            let formats = renderer.egl_context().dmabuf_render_formats().clone();
            (node, by_format(formats))
        });
    state.capture.card = card;
    // The node programs draw on; the card's own where it has no such node.
    let drawing = node
        .node_with_type(NodeType::Render)
        .and_then(Result::ok)
        .unwrap_or(node);
    buffers::announce::<State>(
        &mut state.dmabuf_state,
        &state.display_handle,
        Some(drawing.dev_id()),
        renderer.dmabuf_formats(),
    );
    state.modifier = Modifier::Super;
    let mut flags = FrameFlags::DEFAULT;
    // For virtual machines and odd hardware whose pointer plane misbehaves.
    if std::env::var_os("NODALIX_NO_CURSOR_PLANE").is_some() {
        flags.remove(FrameFlags::ALLOW_CURSOR_PLANE_SCANOUT);
    }
    state.backend = Some(Backend::Session(Box::new(Session {
        session: session.clone(),
        renderer,
        manager,
        scanner: DrmScanner::new(),
        profile: Profile::load(),
        trial: None,
        watchers: live::Watchers::default(),
        sequence: 0,
        screens: Vec::new(),
        cursors: Cursors::new(),
        handle: event_loop.handle(),
        active: true,
        flags,
    })));
    state.scan_screens();
    let Some(first) = state
        .space
        .outputs()
        .next()
        .and_then(|output| state.space.output_geometry(output))
    else {
        return Err(format!(
            "no screen is connected to {}; NODALIX_DRM_DEVICE chooses another card",
            path.display()
        )
        .into());
    };
    // The pointer starts in the middle, where it is easy to find.
    if let Some(pointer) = state.seat.get_pointer() {
        pointer.set_location(first.to_f64().loc + first.to_f64().size.downscale(2.0).to_point());
    }

    let mut libinput =
        Libinput::new_with_udev::<LibinputSessionInterface<LibSeatSession>>(session.into());
    libinput
        .udev_assign_seat(&seat)
        .map_err(|()| "could not read the keyboard and mouse")?;
    let handle = event_loop.handle();
    match live::listen(&state.socket_name) {
        Ok((listener, cleanup)) => {
            handle.insert_source(
                Generic::new(listener, Interest::READ, Trigger::Level),
                move |_, listener, state| {
                    let _guard = &cleanup;
                    if let Ok((stream, _)) = listener.accept() {
                        state.start_screen_trial(stream);
                    }
                    Ok(PostAction::Continue)
                },
            )?;
        }
        Err(error) => tracing::warn!(%error,"live display settings unavailable"),
    }
    let devices = std::rc::Rc::new(std::cell::RefCell::new(Vec::<InputDevice>::new()));
    let settings = std::rc::Rc::new(std::cell::Cell::new([pointer::Preferences::default(); 2]));
    let (sender, updates) = smithay::reexports::calloop::channel::channel();
    let pointer_watch = pointer::follow(sender);
    let known = devices.clone();
    let prefs = settings.clone();
    handle.insert_source(updates, move |event, (), state| {
        use smithay::reexports::calloop::channel::Event;
        match event {
            Event::Msg(pointer::Update::Device(pref)) => {
                let mut current = prefs.get();
                current[pref.index()] = pref;
                prefs.set(current);
                for device in known.borrow_mut().iter_mut() {
                    pref.apply(device);
                }
            }
            Event::Msg(pointer::Update::Size(size)) => {
                if let Some(session) = state.session()
                    && session.cursors.resize(size)
                {
                    session.queue_redraw();
                }
            }
            Event::Msg(pointer::Update::Theme(theme)) => {
                if let Some(session) = state.session()
                    && session.cursors.change_theme(theme)
                {
                    session.queue_redraw();
                }
            }
            Event::Closed => {}
        }
    })?;
    handle.insert_source(
        LibinputInputBackend::new(libinput.clone()),
        move |mut event, _, state| {
            let _keep_alive = &pointer_watch;
            match &mut event {
                InputEvent::DeviceAdded { device } => {
                    configure(device);
                    if device.config_accel_is_available() {
                        for pref in settings.get() {
                            pref.apply(device);
                        }
                        devices.borrow_mut().push(device.clone());
                    }
                }
                InputEvent::DeviceRemoved { device } => {
                    devices.borrow_mut().retain(|d| d != device)
                }
                _ => {}
            }
            state.handle_input(event);
        },
    )?;
    handle.insert_source(session_events, move |event, &mut (), state| match event {
        SessionEvent::PauseSession => {
            state.dismiss_edge();
            state.interrupt_swipe();
            state.cancel_screen_trial();
            libinput.suspend();
            if let Some(Backend::Session(session)) = &mut state.backend {
                session.active = false;
                session.manager.pause();
            }
        }
        SessionEvent::ActivateSession => {
            if libinput.resume().is_err() {
                tracing::error!("could not read the keyboard and mouse again");
            }
            state.resume_screens();
        }
    })?;
    handle.insert_source(drm_events, |event, _, state| match event {
        DrmEvent::VBlank(crtc) => state.frame_shown(crtc),
        DrmEvent::Error(error) => tracing::warn!(%error, "the graphics card reported a problem"),
    })?;
    handle.insert_source(UdevBackend::new(&seat)?, move |event, _, state| {
        if let UdevEvent::Changed { device_id } = event
            && device_id == node.dev_id()
        {
            state.scan_screens();
        }
    })?;
    Ok(())
}

impl State {
    fn session(&mut self) -> Option<&mut Session> {
        match &mut self.backend {
            Some(Backend::Session(session)) => Some(session),
            _ => None,
        }
    }

    /// The real screens, taken out to work on them; a window inside another desktop stays.
    fn take_session(&mut self) -> Option<Box<Session>> {
        match self.backend.take() {
            Some(Backend::Session(session)) => Some(session),
            other => {
                self.backend = other;
                None
            }
        }
    }

    /// Whether a screen is lit; nothing where it cannot be switched.
    pub fn screen_is_on(&mut self, output: &Output) -> Option<bool> {
        let screen = self
            .session()?
            .screens
            .iter()
            .find(|screen| screen.output == *output)?;
        screen.picture.as_ref().map(|_| !screen.off)
    }

    pub fn switch_screen(&mut self, output: &Output, on: bool) {
        if let Some(session) = self.session() {
            for screen in &mut session.screens {
                if screen.output == *output {
                    screen.switch(on);
                }
            }
        }
    }

    /// Somebody is there: nothing stays dark.
    pub fn wake_screens(&mut self) {
        if let Some(session) = self.session() {
            for screen in &mut session.screens {
                screen.switch(true);
            }
        }
    }

    fn resume_screens(&mut self) {
        if let Some(session) = self.session() {
            if let Err(error) = session.manager.lock().activate(false) {
                tracing::warn!(%error, "could not take the screens back");
            }
            session.active = true;
            for screen in &mut session.screens {
                screen.off = false;
                screen.pace = Pace::default();
                if let Some(picture) = &screen.picture {
                    picture.reset_buffers();
                }
                screen.pace.want();
            }
        }
        // Screens may have been plugged or unplugged while another console had them.
        self.scan_screens();
    }

    fn output_bounds(&self, session: &Session) -> Vec<(String, Bounds)> {
        session
            .screens
            .iter()
            .filter_map(|screen| {
                let output = &screen.output;
                Some((screen.port.clone(), self.space.output_geometry(output)?))
            })
            .collect()
    }

    fn start_screen_trial(&mut self, stream: std::os::unix::net::UnixStream) {
        if self.lock.locked {
            return;
        }
        let Some(session) = self.session() else {
            return;
        };
        if !session.active || session.trial.is_some() {
            return;
        }
        let Ok(trial) = Trial::new(stream, Instant::now()) else {
            return;
        };
        session.trial = Some(trial);
        session.sequence = session.sequence.wrapping_add(1);
        let seq = session.sequence;
        // Only a live transaction owns a timer. No polling between edits.
        let result = session.handle.insert_source(
            Timer::from_duration(Duration::ZERO),
            move |_, _, state| {
                if state.advance_screen_trial(seq) {
                    TimeoutAction::ToDuration(Duration::from_millis(50))
                } else {
                    TimeoutAction::Drop
                }
            },
        );
        if let Err(error) = result {
            session.trial = None;
            tracing::warn!(%error,"could not start a screen preview");
        }
    }

    fn advance_screen_trial(&mut self, seq: u64) -> bool {
        if self.lock.locked {
            self.cancel_screen_trial();
            return false;
        }
        let Some(session) = self.session() else {
            return false;
        };
        if session.sequence != seq {
            return false;
        }
        let Some(trial) = session.trial.as_mut() else {
            return false;
        };
        match trial.step(Instant::now()) {
            Step::Wait => return true,
            Step::Keep => {
                session.trial = None;
                return false;
            }
            Step::Stop => {}
            action @ (Step::Query | Step::Watch) => {
                let mut text = String::new();
                for screen in &session.screens {
                    screen.catalog(&mut text);
                }
                let sent = match action {
                    Step::Watch => session.watchers.subscribe(trial, &text),
                    _ => trial.catalog(&text),
                };
                if let Err(error) = sent {
                    tracing::debug!(%error, "could not send the screen modes");
                }
            }
            Step::Verify => {
                if session.screens.iter().any(|s| s.proof != Proof::Ready) {
                    return true;
                }
                if trial.started(Instant::now()).is_ok() {
                    return true;
                }
            }
            Step::Apply(profile) => {
                if !session
                    .screens
                    .iter()
                    .any(|s| s.picture.is_some() && !s.off)
                {
                    session.trial = None;
                    return false;
                }
                let previous = Previous {
                    profile: session.profile.clone(),
                    order: session.screens.iter().map(|s| s.port.clone()).collect(),
                    actual: session
                        .screens
                        .iter()
                        .map(|s| (s.port.clone(), s.active))
                        .collect(),
                };
                trial.stage(previous, Instant::now());
                if self.install_profile(profile, None) {
                    return true;
                }
            }
        }
        self.cancel_screen_trial();
        false
    }

    pub(crate) fn cancel_screen_trial(&mut self) {
        if let Some(previous) = self
            .session()
            .and_then(|s| s.trial.take())
            .and_then(|t| t.previous)
        {
            self.install_profile(previous.profile.clone(), Some(&previous));
        }
    }

    fn install_profile(&mut self, profile: Profile, restore: Option<&Previous>) -> bool {
        let Some(mut session) = self.take_session() else {
            return false;
        };
        let before = self.output_bounds(&session);
        let ok = session.prepare_modes(&profile, restore);
        if !ok && restore.is_none() {
            self.backend = Some(Backend::Session(session));
            return false;
        }
        session.screens.sort_by_key(|s| match restore {
            Some(old) => old
                .order
                .iter()
                .position(|name| name == &s.port)
                .unwrap_or(old.order.len()),
            None => profile.rank(&s.port),
        });
        for screen in &mut session.screens {
            if restore.is_some() {
                screen.proof = Proof::Ready;
            }
            screen.publish_mode(&profile);
        }
        session.profile = profile;
        self.lay_out(&session, before);
        self.backend = Some(Backend::Session(session));
        self.wallpaper_source.resize(self.largest_screen());
        self.refresh_pointer();
        self.queue_redraw();
        ok
    }

    /// Finds out what is plugged in and lays the screens out again.
    fn scan_screens(&mut self) {
        self.cancel_screen_trial();
        // Taken out while working, which also needs the rest of the engine.
        let Some(mut session) = self.take_session() else {
            return;
        };
        let before = self.output_bounds(&session);
        match session.scanner.scan_connectors(session.manager.device()) {
            Ok(events) => {
                for event in events {
                    match event {
                        DrmScanEvent::Connected {
                            connector,
                            crtc: Some(crtc),
                        } => self.plug(&mut session, &connector, crtc),
                        DrmScanEvent::Disconnected {
                            connector,
                            crtc: Some(_),
                        } => self.unplug(&mut session, connector.handle()),
                        DrmScanEvent::Changed {
                            connector,
                            crtc: Some(crtc),
                        } => {
                            self.unplug(&mut session, connector.handle());
                            self.plug(&mut session, &connector, crtc);
                        }
                        _ => {}
                    }
                }
            }
            Err(error) => tracing::warn!(%error, "could not look for screens"),
        }
        let profile = &session.profile;
        session.screens.sort_by_key(|s| profile.rank(&s.port));
        self.lay_out(&session, before);
        session.watchers.changed();
        self.backend = Some(Backend::Session(session));
        self.wallpaper_source.resize(self.largest_screen());
        self.queue_redraw();
    }

    fn plug(&mut self, session: &mut Session, connector: &connector::Info, crtc: crtc::Handle) {
        let name = format!(
            "{}-{}",
            connector.interface().as_str(),
            connector.interface_id()
        );
        let modes: Vec<_> = connector
            .modes()
            .iter()
            .copied()
            .filter(|m| m.hsync().2 != 0 && m.vsync().2 != 0)
            .filter(|m| m.size().0 > 0 && m.size().1 > 0 && timing(*m).refresh > 0)
            .collect();
        let Some(&wanted) = modes
            .iter()
            .find(|mode| mode.mode_type().contains(ModeTypeFlags::PREFERRED))
            .or_else(|| modes.first())
        else {
            tracing::warn!(name, "a screen with no modes");
            return;
        };
        let mode = Mode::from(wanted);
        let (width_mm, height_mm) = connector.size().unwrap_or_default();
        let kept = session
            .screens
            .iter()
            .position(|screen| screen.picture.is_none());
        let (output, global) = match kept {
            Some(index) => {
                let screen = session.screens.remove(index);
                (screen.output, screen.global)
            }
            None => {
                let size = |mm: u32| i32::try_from(mm).unwrap_or_default();
                let output = Output::new(
                    name.clone(),
                    PhysicalProperties {
                        size: (size(width_mm), size(height_mm)).into(),
                        subpixel: connector.subpixel().into(),
                        make: "Unknown".into(),
                        model: "Unknown".into(),
                        serial_number: "Unknown".into(),
                    },
                );
                let global = output.create_global::<State>(&self.display_handle);
                (output, global)
            }
        };
        let chosen = std::env::var("NODALIX_SCALE").ok();
        let auto_scale = scale_for(mode.size.w, width_mm, chosen.as_deref());
        let scale = session.profile.scale(&name).unwrap_or(auto_scale);
        output.set_preferred(mode);
        output.change_current_state(
            Some(mode),
            Some(Transform::Normal),
            Some(Scale::Fractional(scale)),
            None,
        );
        // Without the extra planes: several drivers show them wrongly.
        let planes = session
            .manager
            .device()
            .planes(&crtc)
            .ok()
            .map(|mut planes| {
                planes.overlay.clear();
                planes
            });
        let picture = session
            .manager
            .lock()
            .initialize_output::<_, Frame>(
                crtc,
                wanted,
                &[connector.handle()],
                &output,
                planes,
                &mut session.renderer,
                &DrmOutputRenderElements::default(),
            )
            .map_err(|error| tracing::error!(name, %error, "could not use a screen"))
            .ok();
        if picture.is_none() && kept.is_none() {
            self.display_handle.remove_global::<State>(global);
            return;
        }
        let mut timings = vec![wanted];
        for raw in modes {
            if !raw.flags().contains(ModeFlags::INTERLACE)
                && !timings.iter().any(|&item| timing(item) == timing(raw))
            {
                timings.push(raw);
            }
        }
        let mut screen = Screen {
            port: name,
            active: timing(wanted),
            width_mm,
            timings,
            proof: Proof::Ready,
            crtc,
            connector: connector.handle(),
            output,
            global,
            picture,
            pace: Pace::default(),
            off: false,
        };
        if let Some(&saved) = session.profile.timings.get(&screen.port)
            && saved != screen.active
            && screen.set_mode(saved, false)
        {
            screen.publish_mode(&session.profile);
        }
        tracing::info!(port = screen.port, mode = %screen.active, "screen connected");
        session.screens.push(screen);
    }

    fn unplug(&mut self, session: &mut Session, connector: connector::Handle) {
        let Some(index) = session
            .screens
            .iter()
            .position(|screen| screen.connector == connector)
        else {
            return;
        };
        if session.screens.len() == 1 {
            // Programs cope badly with a desktop without screens: keep this one, unseen.
            session.screens[index].picture = None;
            return;
        }
        let screen = session.screens.remove(index);
        let to = session.screens[0].output.clone();
        // Bars move to a screen that is still there.
        let layers: Vec<_> = layer_map_for_output(&screen.output)
            .layers()
            .cloned()
            .collect();
        for layer in layers {
            layer_map_for_output(&screen.output).unmap_layer(&layer);
            // Each screen has its own bar and dock: those of this one leave with it.
            if [dock::BAR, dock::NAMESPACE].contains(&layer.namespace()) {
                layer.layer_surface().send_close();
                continue;
            }
            if let Err(error) = layer_map_for_output(&to).map_layer(&layer) {
                tracing::warn!(?error, "could not move a bar");
            }
        }
        self.space.unmap_output(&screen.output);
        self.docks.remove(&screen.output);
        self.display_handle.remove_global::<State>(screen.global);
    }

    /// Resolve logical sizes first, then move every workspace through the
    /// same old-to-new coordinate map before fitting snapped clients.
    fn lay_out(&mut self, session: &Session, before: Vec<(String, Bounds)>) {
        let mut active = Vec::new();
        for screen in &session.screens {
            let output = &screen.output;
            if self.space.output_geometry(output).is_none() {
                self.space.map_output(output, (0, 0));
            }
            if let Some(bounds) = self.space.output_geometry(output) {
                active.push((output, bounds.size));
            }
        }
        let sizes: Vec<_> = active.iter().map(|(_, size)| *size).collect();
        let mut screens = Vec::new();
        for ((output, size), origin) in active.into_iter().zip(session.profile.origins(&sizes)) {
            output.change_current_state(None, None, None, Some(origin));
            self.space.map_output(output, origin);
            layer_map_for_output(output).arrange();
            screens.push(Rectangle::new(origin, size));
        }
        let Some(first) = session.screens.first() else {
            return;
        };
        let Some(primary) = screens.first().copied() else {
            return;
        };
        let usable = self.usable_area(&first.output);
        let fallback = if usable.width > 0 && usable.height > 0 {
            windows::rectangle(usable)
        } else {
            primary
        };
        let routes = before
            .into_iter()
            .map(|(port, before)| Route {
                before,
                after: session
                    .screens
                    .iter()
                    .find(|s| s.port == port)
                    .and_then(|s| self.space.output_geometry(&s.output)),
            })
            .collect();
        let desktop = Desktop {
            screens,
            routes,
            fallback,
        };
        let relocate = |window: &Window, at| {
            let next = desktop.window(Rectangle::new(at, window.geometry().size));
            windows::memory(window, |m| {
                if let Some(saved) = &mut m.floating {
                    saved.loc = desktop.window(*saved);
                }
                if next != at {
                    m.morph = None;
                }
            });
            next
        };
        // Map in stacking order, without raising just the moved windows.
        let shown: Vec<_> = self
            .space
            .elements()
            .filter_map(|w| {
                let at = self.space.element_location(w)?;
                Some((w.clone(), at, relocate(w, at)))
            })
            .collect();
        if shown.iter().any(|(_, at, next)| at != next) {
            for (window, _, next) in shown {
                self.space.map_element(window, next, false);
            }
        }
        for (window, at) in self.workspaces.parked_mut().chain(&mut self.minimized) {
            *at = relocate(window, *at);
        }
        self.space.refresh();
        for screen in &session.screens {
            self.fit_snapped(&screen.output);
        }
        self.refresh_output_scales();
        if let Some(pointer) = self.seat.get_pointer() {
            pointer.set_location(desktop.pointer(pointer.current_location()));
        }
    }

    /// Avoid waking a fullscreen game on one monitor for video on another.
    pub(crate) fn queue_video_redraw(&mut self) {
        let Some(mut session) = self.take_session() else {
            self.queue_redraw();
            return;
        };
        if session.active {
            for screen in &mut session.screens {
                if !screen.off
                    && screen.picture.is_some()
                    && self.wallpaper_visible_on(&screen.output)
                {
                    screen.pace.want();
                }
            }
        }
        self.backend = Some(Backend::Session(session));
    }

    /// Draws the screens that have something new to show and are ready for it.
    pub fn draw_pending(&mut self) {
        let Some(mut session) = self.take_session() else {
            return;
        };
        self.update_video_visibility(
            session
                .screens
                .iter()
                .filter(|screen| session.active && !screen.off && screen.picture.is_some())
                .map(|screen| &screen.output),
        );
        if session.active {
            // Asked before drawing, so that the frame where a movement ends is drawn too.
            if self.animations.moving() || self.edge_animating() {
                session.queue_redraw();
            }
            self.prepare_scene();
            for index in 0..session.screens.len() {
                self.view_shown(&session.screens[index].output);
                self.draw_screen(&mut session, index);
            }
        }
        self.backend = Some(Backend::Session(session));
    }

    fn draw_screen(&mut self, session: &mut Session, index: usize) {
        let Session {
            renderer,
            screens,
            cursors,
            handle,
            flags,
            ..
        } = session;
        let screen = &mut screens[index];
        if screen.off {
            return;
        }
        let Some(picture) = screen.picture.as_mut() else {
            return;
        };
        if !screen.pace.start() {
            return;
        }
        let output = screen.output.clone();
        let mut elements = self.pointer_elements(renderer, cursors, &output);
        elements.extend(self.screen_elements(renderer, &output));
        let queued = match picture.render_frame(renderer, &elements, BACKGROUND, *flags) {
            Ok(frame) if !frame.is_empty => {
                // Some drivers cannot wait by themselves for the drawing to end.
                if frame.needs_sync()
                    && let PrimaryPlaneElement::Swapchain(element) = &frame.primary_element
                    && element.sync.wait().is_err()
                {
                    tracing::debug!("the wait for a picture was interrupted");
                }
                drop(frame);
                picture
                    .queue_frame(())
                    .map_err(|error| tracing::warn!(%error, "could not show a picture"))
                    .is_ok()
            }
            Ok(_) => false,
            Err(error) => {
                tracing::warn!(%error, "could not draw");
                screen.pace.want();
                false
            }
        };
        screen.pace.hold();
        tracing::trace!(screen = output.name(), queued, "drew");
        self.serve_captures(renderer, &output, queued);
        if queued {
            screen.proof.queued();
            self.lock_drawn();
            self.send_frames(&output);
            return;
        }
        // Nothing went to the screen, so nothing will say when: wait about one frame.
        let refresh = output.current_mode().map_or(60_000, |mode| mode.refresh);
        let wait = Duration::from_secs_f64(1000.0 / f64::from(refresh.max(1000)));
        let crtc = screen.crtc;
        let timer = handle.insert_source(Timer::from_duration(wait), move |_, _, state| {
            state.frame_elapsed(crtc);
            TimeoutAction::Drop
        });
        if let Err(error) = timer {
            tracing::warn!(%error, "could not wait for the next picture");
            screen.pace.release();
        }
    }

    fn frame_shown(&mut self, crtc: crtc::Handle) {
        let Some(session) = self.session() else {
            return;
        };
        if let Some(screen) = session.screens.iter_mut().find(|s| s.crtc == crtc) {
            if let Some(picture) = &screen.picture {
                match picture.frame_submitted() {
                    Err(error) => tracing::warn!(%error, "a picture was lost"),
                    Ok(_) if screen.proof == Proof::AwaitFlip => {
                        let current = picture.with_compositor(|c| c.current_mode());
                        if current.hsync().2 != 0 && current.vsync().2 != 0 {
                            screen.proof.presented(timing(current), screen.active);
                        }
                    }
                    Ok(_) => {}
                }
            }
            screen.pace.release();
        }
    }

    fn frame_elapsed(&mut self, crtc: crtc::Handle) {
        let Some(session) = self.session() else {
            return;
        };
        let Some(screen) = session.screens.iter_mut().find(|s| s.crtc == crtc) else {
            return;
        };
        screen.pace.release();
        let output = screen.output.clone();
        self.send_frames(&output);
    }
}

#[cfg(test)]
mod tests {
    use super::scale_for;

    #[test]
    fn dense_screens_are_enlarged() {
        // A 27 inch 1440p monitor, a 14 inch 1080p laptop and a 13 inch 4K laptop.
        assert_eq!(scale_for(2560, 597, None), 1.0);
        assert_eq!(scale_for(1920, 309, None), 1.5);
        assert_eq!(scale_for(3840, 286, None), 2.0);
    }

    #[test]
    fn sizes_that_make_no_sense_are_ignored() {
        assert_eq!(scale_for(3840, 0, None), 1.0);
        assert_eq!(scale_for(1920, 16, None), 1.0);
    }

    #[test]
    fn the_chosen_scale_wins_if_it_is_reasonable() {
        assert_eq!(scale_for(1920, 309, Some("1.25")), 1.25);
        assert_eq!(scale_for(1920, 309, Some("40")), 1.5);
        assert_eq!(scale_for(1920, 309, Some("big")), 1.5);
    }
}
