// SPDX-License-Identifier: GPL-3.0-or-later
//! Everything the engine keeps: the Wayland protocols it speaks and the windows it holds.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    ffi::OsString,
    process::Command,
    sync::{Arc, OnceLock},
    time::Instant,
};

use smithay::{
    backend::{
        input::Keycode,
        renderer::{element::Id, gles::GlesRenderer},
        winit::WinitGraphicsBackend,
    },
    desktop::{PopupManager, Space, Window},
    input::{Seat, SeatState, keyboard::XkbConfig, pointer::CursorImageStatus},
    output::Output,
    reexports::wayland_server::protocol::wl_surface::WlSurface,
    reexports::{
        calloop::{
            EventLoop, Interest, LoopHandle, LoopSignal, Mode, PostAction, RegistrationToken,
            generic::Generic,
        },
        wayland_server::{
            Display, DisplayHandle,
            backend::{ClientData, ClientId, DisconnectReason},
        },
    },
    wayland::session_lock::SessionLockManagerState,
    wayland::{
        compositor::{CompositorClientState, CompositorState},
        cursor_shape::CursorShapeManagerState,
        dmabuf::DmabufState,
        foreign_toplevel_list::ForeignToplevelListState,
        fractional_scale::FractionalScaleManagerState,
        output::OutputManagerState,
        pointer_constraints::PointerConstraintsState,
        relative_pointer::RelativePointerManagerState,
        selection::{
            data_device::DataDeviceState, ext_data_control::DataControlState,
            primary_selection::PrimarySelectionState,
        },
        shell::{
            wlr_layer::WlrLayerShellState,
            xdg::{XdgShellState, decoration::XdgDecorationState},
        },
        shm::ShmState,
        socket::ListeningSocketSource,
        viewporter::ViewporterState,
        xdg_activation::XdgActivationState,
    },
    wayland::{idle_inhibit::IdleInhibitManagerState, idle_notify::IdleNotifierState},
};

use crate::{
    anim::Animations,
    binds::Modifier,
    capture, dock, draw,
    ghost::Ghost,
    keyboard,
    lock::Lock,
    mosaic::{Mosaic, Preview},
    overview::Overview,
    power, switcher, toplevels,
    toplevels::Toplevels,
    trust,
    tty::Session,
    wallpaper,
    wallpaper::Wallpaper,
    workspace_protocol,
    workspace_protocol::WorkspaceList,
    workspaces::Parked,
    workspaces::Workspaces,
    x11::X11,
};

/// Where the engine draws and reads from.
pub enum Backend {
    /// A window inside another desktop.
    Nested(Box<WinitGraphicsBackend<GlesRenderer>>),
    /// The real screens, keyboard and mouse.
    Session(Box<Session>),
}

impl Backend {
    pub fn renderer(&mut self) -> &mut GlesRenderer {
        match self {
            Backend::Nested(backend) => backend.renderer(),
            Backend::Session(session) => &mut session.renderer,
        }
    }
}

pub struct State {
    pub started: Instant,
    pub socket_name: OsString,
    pub display_handle: DisplayHandle,
    pub loop_signal: LoopSignal,

    pub space: Space<Window>,
    /// Windows that exist but have not drawn yet, so they have no size to be placed by.
    pub pending: Vec<Window>,
    /// Still listed and focusable, but outside the mapped scene.
    pub minimized: Vec<Parked>,
    pub popups: PopupManager,
    pub workspaces: Workspaces<Parked>,
    pub workspace_list: WorkspaceList,
    pub opened: usize,

    pub compositor_state: CompositorState,
    pub xdg_shell_state: XdgShellState,
    pub layer_shell_state: WlrLayerShellState,
    pub shm_state: ShmState,
    pub dmabuf_state: DmabufState,
    pub seat_state: SeatState<State>,
    pub data_device_state: DataDeviceState,
    pub primary_selection_state: PrimarySelectionState,
    pub data_control_state: DataControlState,
    pub xdg_activation_state: XdgActivationState,
    pub foreign_toplevel_state: ForeignToplevelListState,
    pub capture: capture::Capture,
    pub toplevels: Toplevels,

    pub seat: Seat<State>,
    pub cursor: CursorImageStatus,
    pub modifier: Modifier,
    /// Keys taken by a shortcut: their release must not reach the program either.
    pub swallowed: HashSet<Keycode>,
    pub lock: Lock,
    /// Windows that have closed and are still being seen off.
    pub ghosts: Vec<Ghost>,
    pub idle_notifier: IdleNotifierState<State>,
    /// The surfaces that ask for the screen not to be taken as unused.
    pub inhibiting: Vec<WlSurface>,
    pub loop_handle: LoopHandle<'static, State>,
    /// The media key held down and what repeats it.
    pub repeating: Option<(Keycode, RegistrationToken)>,

    pub backend: Option<Backend>,
    /// The display of X11 programs, when they can be served.
    pub x11: Option<X11>,
    pub accent: nodalia_theme::Accent,
    pub animations: Animations,
    pub overview: Overview,
    pub swipe: crate::input::Swipe,
    /// The Super key, while nothing else has been pressed with it.
    pub tap: Option<Keycode>,
    /// A button whose press the overview took, so its release is taken too.
    pub taken_button: Option<u32>,
    pub wallpaper: Option<Wallpaper>,
    pub previous_wallpaper: Option<(Wallpaper, Instant)>,
    pub frost: crate::frost::Frost,
    pub wallpaper_source: wallpaper::Source,
    pub mosaic: Mosaic,
    pub multitasking: crate::multitasking::Controller,
    pub workspace_indicator: crate::workspaces::Indicator,
    /// A window being dragged by the pointer.
    pub carried: Option<Window>,
    pub edge_drag: crate::edge::EdgeDrag,
    /// Where it would go if let go.
    pub preview: Option<Preview>,
    /// For each screen, how far its dock is out of the way.
    pub docks: HashMap<Output, dock::Docked>,
    /// Names of the rectangles drawn, kept so that only what changes is drawn again.
    pub paint: RefCell<Vec<Id>>,
    pub switcher: switcher::Switcher,
    /// The names and the round cards drawn, and the font for them.
    pub pictures: draw::Pictures,
}

impl State {
    /// The pixels it takes to cover any of the screens.
    pub fn largest_screen(&self) -> (u32, u32) {
        self.space
            .outputs()
            .filter_map(smithay::output::Output::current_mode)
            .fold((1, 1), |(w, h), mode| {
                let side = |value: i32| u32::try_from(value).unwrap_or(1);
                (w.max(side(mode.size.w)), h.max(side(mode.size.h)))
            })
    }

    pub fn new(
        event_loop: &mut EventLoop<'static, State>,
        display: Display<State>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let dh = display.handle();
        // Only the shell's lock: another could keep everyone out, or only seem to lock.
        let lock = Lock::new(SessionLockManagerState::new::<Self, _>(
            &dh,
            trust::of_the_shell,
        ));
        IdleInhibitManagerState::new::<Self>(&dh);
        let dh_kept = dh.clone();

        let compositor_state = CompositorState::new::<Self>(&dh);
        let xdg_shell_state = XdgShellState::new::<Self>(&dh);
        XdgDecorationState::new::<Self>(&dh);
        let layer_shell_state =
            WlrLayerShellState::new_with_filter::<Self, _>(&dh, trust::of_the_shell);
        let shm_state = ShmState::new::<Self>(&dh, vec![]);
        OutputManagerState::new_with_xdg_output::<Self>(&dh);
        ViewporterState::new::<Self>(&dh);
        // Standard client shapes use the same live size and theme as the desktop.
        CursorShapeManagerState::new::<Self>(&dh);
        // What games need to take hold of the mouse.
        PointerConstraintsState::new::<Self>(&dh);
        RelativePointerManagerState::new::<Self>(&dh);
        FractionalScaleManagerState::new::<Self>(&dh);
        let data_device_state = DataDeviceState::new::<Self>(&dh);
        let primary_selection_state = PrimarySelectionState::new::<Self>(&dh);
        let data_control_state = DataControlState::new::<Self, _>(
            &dh,
            Some(&primary_selection_state),
            trust::of_the_shell,
        );
        let xdg_activation_state = XdgActivationState::new::<Self>(&dh);
        let foreign_toplevel_state =
            ForeignToplevelListState::new_with_filter::<Self>(&dh, trust::may_capture);

        let capture = capture::Capture::new(&dh);
        toplevels::announce_global(&dh);
        workspace_protocol::announce_global(&dh);
        crate::mosaic::protocol::announce(&dh);
        power::announce_global(&dh);

        let mut seat_state = SeatState::new();
        let mut seat: Seat<Self> = seat_state.new_wl_seat(&dh, "seat0");
        let layout = keyboard::chosen();
        let xkb = XkbConfig {
            layout: &layout.layout,
            variant: &layout.variant,
            ..XkbConfig::default()
        };
        let (delay, rate) = keyboard::repeat();
        if seat.add_keyboard(xkb, delay, rate).is_err() {
            tracing::warn!(?layout, "unknown keyboard layout, using the default one");
            seat.add_keyboard(XkbConfig::default(), delay, rate)?;
        }
        seat.add_pointer();

        let socket = ListeningSocketSource::new_auto()?;
        let socket_name = socket.socket_name().to_os_string();
        let handle = event_loop.handle();
        handle.insert_source(socket, |stream, (), state: &mut State| {
            let data = Arc::new(ClientState::default());
            match state.display_handle.insert_client(stream, data) {
                Ok(client) => trust::greet(&client, &state.display_handle),
                Err(error) => tracing::warn!(%error, "a program could not connect"),
            }
        })?;
        handle.insert_source(
            Generic::new(display, Interest::READ, Mode::Level),
            |_, display, state| {
                // SAFETY: the display is owned by this source and never dropped from here.
                let dispatched = unsafe { display.get_mut().dispatch_clients(state) };
                if let Err(error) = dispatched {
                    tracing::warn!(%error, "could not read from the programs");
                }
                Ok(PostAction::Continue)
            },
        )?;

        Ok(Self {
            started: Instant::now(),
            socket_name,
            display_handle: dh,
            loop_signal: event_loop.get_signal(),
            space: Space::default(),
            pending: Vec::new(),
            minimized: Vec::new(),
            popups: PopupManager::default(),
            workspaces: Workspaces::default(),
            workspace_list: WorkspaceList::default(),
            opened: 0,
            compositor_state,
            xdg_shell_state,
            layer_shell_state,
            shm_state,
            dmabuf_state: DmabufState::new(),
            seat_state,
            data_device_state,
            primary_selection_state,
            data_control_state,
            xdg_activation_state,
            foreign_toplevel_state,
            capture,
            toplevels: Toplevels::default(),
            seat,
            cursor: CursorImageStatus::default_named(),
            modifier: Modifier::Super,
            swallowed: HashSet::new(),
            lock,
            ghosts: Vec::new(),
            idle_notifier: IdleNotifierState::new(&dh_kept, event_loop.handle()),
            inhibiting: Vec::new(),
            loop_handle: event_loop.handle(),
            repeating: None,
            backend: None,
            x11: None,
            animations: Animations::new(),
            overview: Overview::default(),
            swipe: crate::input::Swipe::default(),
            tap: None,
            taken_button: None,
            wallpaper: None,
            previous_wallpaper: None,
            frost: crate::frost::Frost::default(),
            accent: nodalix_accent::Tone::default().token(),
            wallpaper_source: wallpaper::Source::default(),
            mosaic: Mosaic::default(),
            multitasking: crate::multitasking::Controller::default(),
            workspace_indicator: Default::default(),
            carried: None,
            edge_drag: Default::default(),
            preview: None,
            docks: HashMap::new(),
            paint: RefCell::default(),
            switcher: switcher::Switcher::default(),
            pictures: draw::Pictures::default(),
        })
    }

    /// Draw again soon. Nothing is drawn while nothing changes.
    pub fn queue_redraw(&mut self) {
        match &mut self.backend {
            Some(Backend::Nested(backend)) => backend.window().request_redraw(),
            // Drawn once the events in hand have been dealt with.
            Some(Backend::Session(session)) => session.queue_redraw(),
            None => {}
        }
    }

    /// Starts a program inside this session.
    pub fn spawn(&self, program: &str) {
        self.spawn_with(program, &[]);
    }

    pub fn spawn_with(&self, program: &str, arguments: &[&str]) {
        let mut command = Command::new(program);
        command
            .args(arguments)
            .env("WAYLAND_DISPLAY", &self.socket_name)
            .env("XDG_SESSION_TYPE", "wayland")
            .env("XDG_CURRENT_DESKTOP", "Nodalix");
        // The shell only offers to log out when this engine is the session.
        if let Some(Backend::Session(session)) = &self.backend {
            command.env("NODALIX_SESSION", "1");
            session.configure_cursor(&mut command);
        } else {
            command.env_remove("NODALIX_SESSION");
        }
        match &self.x11 {
            Some(x11) => command.env("DISPLAY", x11.name()),
            // X11 programs must not open on the desktop outside.
            None => command.env_remove("DISPLAY"),
        };
        command.env_remove("NODALIX_PANEL_STRIP");
        if crate::beside("nodalix-panel").as_deref() == Some(program)
            && let Err(error) = self
                .wallpaper_source
                .attach(&mut command, self.wallpaper.as_ref())
        {
            tracing::warn!(%error, "panel will use its fallback shade");
        }
        let child = command.spawn();
        match child {
            // Waiting on a thread keeps closed programs from lingering as zombies.
            Ok(mut child) => {
                std::thread::spawn(move || child.wait());
            }
            Err(error) => tracing::warn!(program, %error, "could not start"),
        }
    }
}

#[derive(Default)]
pub struct ClientState {
    pub compositor_state: CompositorClientState,
    /// Whether it is one of the shell's programs.
    pub shell: OnceLock<bool>,
    /// Whether it is the service that shares screens.
    pub portal: OnceLock<bool>,
    /// A restricted role, independent of shell and portal privileges.
    pub installer: OnceLock<bool>,
}

impl ClientData for ClientState {
    fn initialized(&self, _client_id: ClientId) {}
    fn disconnected(&self, _client_id: ClientId, _reason: DisconnectReason) {}
}
