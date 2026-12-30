// SPDX-License-Identifier: GPL-3.0-or-later
//! The engine on the real screens: DRM to draw, libinput to read, libseat to be allowed both.
//!
//! One graphics card draws, and the screens wired to it are the ones used.

use std::{path::PathBuf, time::Duration};

use crate::{monitors, prefs};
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
    desktop::layer_map_for_output,
    output::{Mode, Output, PhysicalProperties, Scale},
    reexports::{
        calloop::{
            EventLoop, LoopHandle,
            timer::{TimeoutAction, Timer},
        },
        drm::control::{ModeTypeFlags, connector, crtc},
        input::Libinput,
        rustix::fs::OFlags,
        wayland_server::backend::GlobalId,
    },
    utils::{DeviceFd, Point, Rectangle, Transform},
};
use smithay_drm_extras::drm_scanner::{DrmScanEvent, DrmScanner};

use crate::{
    State,
    binds::Modifier,
    cursor::Cursors,
    dock, geometry,
    pace::Pace,
    render::{BACKGROUND, Frame},
    state::Backend,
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

struct Screen {
    /// What the kernel calls its socket.
    name: String,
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
    fn switch(&mut self, on: bool) {
        let Some(picture) = &self.picture else {
            return;
        };
        if on == !self.off {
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
        self.off = !on;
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
    /// In the order they were plugged in, which is their order from left to right.
    screens: Vec<Screen>,
    /// The arrangement GNOME's settings kept for the screens that are plugged in.
    kept: monitors::Arrangement,
    cursors: Cursors,
    handle: LoopHandle<'static, State>,
    /// False while another console has the screens.
    active: bool,
    flags: FrameFlags,
}

impl Session {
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

/// What the kernel calls the socket a screen is in.
fn socket_name(connector: &connector::Info) -> String {
    format!(
        "{}-{}",
        connector.interface().as_str(),
        connector.interface_id()
    )
}

/// How much to enlarge a screen: `NODALIX_SCALE`, or a guess from its dots per inch.
fn scale_for(width_px: i32, width_mm: u32, chosen: Option<&str>) -> f64 {
    if let Some(scale) = chosen.and_then(|text| text.parse::<f64>().ok())
        && (0.5..=4.0).contains(&scale)
    {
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
    let formats = renderer.dmabuf_formats();
    state
        .dmabuf_state
        .create_global::<State>(&state.display_handle, formats);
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
        screens: Vec::new(),
        kept: Default::default(),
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
    handle.insert_source(
        LibinputInputBackend::new(libinput.clone()),
        |mut event, _, state| {
            match &mut event {
                InputEvent::DeviceAdded { device } => {
                    prefs::apply(&state.prefs, device);
                    state.devices.push(device.clone());
                }
                InputEvent::DeviceRemoved { device } => {
                    state.devices.retain(|kept| kept != device);
                }
                _ => {}
            }
            state.handle_input(event);
        },
    )?;
    handle.insert_source(session_events, move |event, &mut (), state| match event {
        SessionEvent::PauseSession => {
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

    /// Finds out what is plugged in and lays the screens out again.
    fn scan_screens(&mut self) {
        // Taken out while working, which also needs the rest of the engine.
        let Some(mut session) = self.take_session() else {
            return;
        };
        match session.scanner.scan_connectors(session.manager.device()) {
            // What left, or changed its ways of showing a picture, is let go of first.
            Ok(events) => {
                for event in events {
                    match event {
                        DrmScanEvent::Disconnected { connector, .. }
                        | DrmScanEvent::Changed { connector, .. } => {
                            self.unplug(&mut session, connector.handle());
                        }
                        DrmScanEvent::Connected { .. } => {}
                    }
                }
            }
            Err(error) => tracing::warn!(%error, "could not look for screens"),
        }
        self.show_wanted(&mut session);
        self.lay_out(&session);
        self.backend = Some(Backend::Session(session));
        self.wallpaper_source.resize(self.largest_screen());
        self.queue_redraw();
    }

    /// Lights the screens that are plugged in and wanted, and darkens those turned off.
    fn show_wanted(&mut self, session: &mut Session) {
        let mut connected: Vec<(connector::Info, crtc::Handle)> = session
            .scanner
            .crtcs()
            .filter(|(info, _)| info.state() == connector::State::Connected)
            .map(|(info, crtc)| (info.clone(), crtc))
            .collect();
        // Left to right in the order of their sockets, when nothing says otherwise.
        connected.sort_by_key(|(info, _)| socket_name(info));
        let names: Vec<String> = connected
            .iter()
            .map(|(info, _)| socket_name(info))
            .collect();
        session.kept = monitors::kept(&names.iter().map(String::as_str).collect::<Vec<_>>());
        let lit = |session: &Session, handle| {
            session
                .screens
                .iter()
                .any(|screen| screen.connector == handle && screen.picture.is_some())
        };
        // The wanted ones first, so that a screen is left to move to.
        for (info, crtc) in &connected {
            if !session.kept.is_off(&socket_name(info)) && !lit(session, info.handle()) {
                self.plug(session, info, *crtc);
            }
        }
        for (info, _) in &connected {
            if session.kept.is_off(&socket_name(info)) && lit(session, info.handle()) {
                self.unplug(session, info.handle());
            }
        }
    }

    fn plug(&mut self, session: &mut Session, connector: &connector::Info, crtc: crtc::Handle) {
        let name = socket_name(connector);
        let kept = monitors::chosen(&session.kept.screens, &name);
        let modes = connector.modes();
        let known: Vec<_> = modes
            .iter()
            .map(|&mode| {
                let shown = Mode::from(mode);
                (
                    shown.size.w,
                    shown.size.h,
                    shown.refresh,
                    mode.mode_type().contains(ModeTypeFlags::PREFERRED),
                )
            })
            .collect();
        let Some(&wanted) = monitors::pick(&known, kept).and_then(|index| modes.get(index)) else {
            tracing::warn!(name, "a screen with no modes");
            return;
        };
        let mode = Mode::from(wanted);
        let (width_mm, height_mm) = connector.size().unwrap_or_default();
        let chosen_scale = kept.map(|kept| kept.scale);
        let transform = kept.map_or(Transform::Normal, |kept| kept.transform);
        let unseen = session
            .screens
            .iter()
            .position(|screen| screen.picture.is_none());
        let (output, global) = match unseen {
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
        let asked = std::env::var("NODALIX_SCALE").ok();
        let scale = match (asked.as_deref(), chosen_scale) {
            (None, Some(kept)) => kept,
            (asked, _) => scale_for(mode.size.w, width_mm, asked),
        };
        output.set_preferred(mode);
        output.change_current_state(
            Some(mode),
            Some(transform),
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
        if picture.is_none() && unseen.is_none() {
            self.display_handle.remove_global::<State>(global);
            return;
        }
        tracing::info!(name, ?mode, scale, "screen connected");
        session.screens.push(Screen {
            name,
            crtc,
            connector: connector.handle(),
            output,
            global,
            picture,
            pace: Pace::default(),
            off: false,
        });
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
        self.space.map_output(&to, (0, 0));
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

    /// Screens where they were kept, the others side by side to their right, and nothing
    /// left where no screen is.
    fn lay_out(&mut self, session: &Session) {
        let asked = std::env::var_os("NODALIX_SCALE").is_some();
        let kept = |screen: &Screen| monitors::chosen(&session.kept.screens, &screen.name);
        let mut order: Vec<&Screen> = session.screens.iter().collect();
        // Those with a place of their own first, so that the rest go past them; then by
        // the order that was kept, and the unknown ones last.
        order.sort_by_key(|screen| {
            kept(screen).map_or((true, true, 0), |kept| (false, !kept.exact, kept.x))
        });
        let mut x = 0;
        for screen in order {
            let chosen = kept(screen);
            let at = match chosen {
                Some(kept) if kept.exact => (kept.x, kept.y),
                _ => (x, 0),
            };
            let scale = chosen
                .filter(|_| !asked)
                .map(|kept| Scale::Fractional(kept.scale));
            let transform = chosen.map(|kept| kept.transform);
            screen
                .output
                .change_current_state(None, transform, scale, Some(at.into()));
            self.space.map_output(&screen.output, at);
            x = x.max(
                at.0 + self
                    .space
                    .output_geometry(&screen.output)
                    .map_or(0, |area| area.size.w),
            );
        }
        let screens: Vec<_> = self
            .space
            .outputs()
            .filter_map(|output| self.space.output_geometry(output))
            .collect();
        let Some(first) = session
            .screens
            .first()
            .and_then(|screen| self.space.output_geometry(&screen.output))
        else {
            return;
        };
        let lost: Vec<_> = self
            .space
            .elements()
            .filter(|window| {
                let at = self.space.element_location(window).unwrap_or_default();
                let area = Rectangle::new(at, window.geometry().size);
                !screens.iter().any(|screen| screen.overlaps(area))
            })
            .cloned()
            .collect();
        let corner = first.loc + Point::from((40, 40));
        for window in lost {
            self.space.map_element(window, corner, false);
        }
        for screen in &session.screens {
            layer_map_for_output(&screen.output).arrange();
            self.fit_snapped(&screen.output);
        }
        if let Some(pointer) = self.seat.get_pointer() {
            let at = geometry::clamp(pointer.current_location(), &screens);
            pointer.set_location(at);
        }
    }

    /// Draws the screens that have something new to show and are ready for it.
    pub fn draw_pending(&mut self) {
        let Some(mut session) = self.take_session() else {
            return;
        };
        if session.active {
            // Asked before drawing, so that the frame where a movement ends is drawn too.
            if self.animations.moving() {
                session.queue_redraw();
            }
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
            if let Some(picture) = &screen.picture
                && let Err(error) = picture.frame_submitted()
            {
                tracing::warn!(%error, "a picture was lost");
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
