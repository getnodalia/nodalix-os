// SPDX-License-Identifier: GPL-3.0-or-later
//! The answers to what programs ask through Wayland.

use smithay::{
    backend::{
        allocator::dmabuf::Dmabuf,
        renderer::{
            ImportDma,
            utils::{on_commit_buffer_handler, with_renderer_surface_state},
        },
    },
    desktop::{
        LayerSurface, PopupKeyboardGrab, PopupKind, PopupPointerGrab, PopupUngrabStrategy, Window,
        WindowSurfaceType, find_popup_root_surface, get_popup_toplevel_coords,
        layer_map_for_output,
    },
    input::{
        Seat, SeatHandler, SeatState,
        dnd::{DnDGrab, DndGrabHandler, GrabType, Source},
        pointer::{CursorImageStatus, Focus, GrabStartData, PointerHandle},
    },
    output::Output,
    reexports::{
        wayland_protocols::xdg::{
            decoration::zv1::server::zxdg_toplevel_decoration_v1::Mode as Decoration,
            shell::server::xdg_toplevel,
        },
        wayland_server::{
            Client, Resource,
            protocol::{
                wl_buffer::WlBuffer, wl_output::WlOutput, wl_seat::WlSeat, wl_surface::WlSurface,
            },
        },
    },
    utils::Serial,
    wayland::{
        buffer::BufferHandler,
        compositor::{
            self, BufferAssignment, CompositorClientState, CompositorHandler, CompositorState,
            SurfaceAttributes,
        },
        dmabuf::{DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier},
        foreign_toplevel_list::{ForeignToplevelListHandler, ForeignToplevelListState},
        fractional_scale::{FractionalScaleHandler, with_fractional_scale},
        output::OutputHandler,
        pointer_constraints::{PointerConstraintsHandler, with_pointer_constraint},
        selection::{
            SelectionHandler,
            data_device::{
                DataDeviceHandler, DataDeviceState, WaylandDndGrabHandler, set_data_device_focus,
            },
            ext_data_control::{DataControlHandler, DataControlState},
            primary_selection::{
                PrimarySelectionHandler, PrimarySelectionState, set_primary_focus,
            },
        },
        shell::{
            wlr_layer::{
                Layer, LayerSurface as WlrLayerSurface, WlrLayerShellHandler, WlrLayerShellState,
            },
            xdg::{
                PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState,
                XdgToplevelSurfaceData, decoration::XdgDecorationHandler,
            },
        },
        shm::{ShmHandler, ShmState},
        xdg_activation::{
            XdgActivationHandler, XdgActivationState, XdgActivationToken, XdgActivationTokenData,
        },
    },
};

use crate::{State, geometry::Snap, grabs::Edges, launcher, state::ClientState, windows::memory};

impl CompositorHandler for State {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor_state
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        &client
            .get_data::<ClientState>()
            .expect("every client is inserted with it")
            .compositor_state
    }

    fn commit(&mut self, surface: &WlSurface) {
        on_commit_buffer_handler::<Self>(surface);
        if !compositor::is_sync_subsurface(surface) {
            let mut root = surface.clone();
            while let Some(parent) = compositor::get_parent(&root) {
                root = parent;
            }
            if let Some(window) = self.window_for(&root) {
                window.on_commit();
                // It has drawn at the size it was asked for: it can set off.
                if memory(&window, |m| m.morph).is_some_and(|morph| {
                    morph.since.is_none() && morph.from.rect.size != window.geometry().size
                }) {
                    self.begin_morph(&window);
                }
                if *surface == root {
                    self.commit_window(&window);
                }
            }
        }
        self.commit_popup(surface);
        self.commit_layer(surface);
        self.queue_redraw();
    }
}

impl State {
    fn commit_window(&mut self, window: &Window) {
        let Some(toplevel) = window.toplevel() else {
            return;
        };
        if !toplevel.is_initial_configure_sent() {
            if crate::windows::installer(window)
                && let Some(output) = self
                    .pointer_output()
                    .or_else(|| self.space.outputs().next().cloned())
                && let Some(screen) = self.space.output_geometry(&output)
            {
                toplevel.with_pending_state(|state| {
                    state.size = Some(screen.size);
                    state.bounds = Some(screen.size);
                    state.states.set(xdg_toplevel::State::Fullscreen);
                });
                toplevel.send_configure();
                return;
            }
            let bounds = self
                .space
                .outputs()
                .next()
                .cloned()
                .map(|o| self.usable_area(&o));
            toplevel.with_pending_state(|state| {
                state.bounds = bounds.map(|area| (area.width, area.height).into());
            });
            toplevel.send_configure();
            return;
        }
        let drawn = with_renderer_surface_state(toplevel.wl_surface(), |s| s.buffer().is_some())
            .unwrap_or(false);
        let waiting = self.pending.iter().position(|pending| pending == window);
        match (waiting, drawn) {
            (Some(index), true) => {
                let window = self.pending.remove(index);
                self.show(&window);
            }
            // A window that takes its picture away is hidden until it draws again.
            (None, false) => {
                self.forget_overview_mark(window);
                self.switcher_remove(window);
                self.reflow_overview(window);
                self.space.unmap_elem(window);
                self.workspaces.retain(|(parked, _)| parked != window);
                self.minimized.retain(|(parked, _)| parked != window);
                self.pending.push(window.clone());
                self.focus_topmost();
            }
            (None, true) => self.anchor_resize(window),
            (Some(_), false) => {}
        }
    }

    fn commit_popup(&mut self, surface: &WlSurface) {
        self.popups.commit(surface);
        if let Some(PopupKind::Xdg(popup)) = self.popups.find_popup(surface)
            && !popup.is_initial_configure_sent()
            && let Err(error) = popup.send_configure()
        {
            tracing::warn!(?error, "could not configure a menu");
        }
    }

    /// Bars, docks and launchers: give them their place and take it from the windows.
    fn commit_layer(&mut self, surface: &WlSurface) {
        let Some(output) = self.space.outputs().find(|output| {
            layer_map_for_output(output)
                .layer_for_surface(surface, WindowSurfaceType::TOPLEVEL)
                .is_some()
        }) else {
            return;
        };
        let output = output.clone();
        let sent = compositor::with_states(surface, |states| {
            states
                .data_map
                .get::<smithay::wayland::shell::wlr_layer::LayerSurfaceData>()
                .is_some_and(|data| data.lock().is_ok_and(|data| data.initial_configure_sent))
        });
        let mut map = layer_map_for_output(&output);
        let changed = map.arrange();
        let Some(layer) = map
            .layer_for_surface(surface, WindowSurfaceType::TOPLEVEL)
            .cloned()
        else {
            return;
        };
        if !sent {
            let scale = output.current_scale().fractional_scale();
            layer.with_surfaces(|_, states| {
                with_fractional_scale(states, |s| s.set_preferred_scale(scale))
            });
            layer.layer_surface().send_configure();
        }
        drop(map);
        if changed {
            self.fit_snapped(&output);
        }
        if sent {
            self.focus_exclusive(&layer);
        }
    }

    /// Maximised and tiled windows follow the free area when a bar appears or leaves.
    pub fn fit_snapped(&mut self, output: &Output) {
        let windows: Vec<Window> = self.space.elements().cloned().collect();
        for window in windows {
            let (snap, fullscreen) = memory(&window, |m| (m.snap, m.fullscreen));
            if self.output_of(&window).as_ref() != Some(output) {
                continue;
            }
            if fullscreen {
                self.set_fullscreen(&window, true);
            } else if let Some(snap) = snap {
                self.snap(&window, snap);
            }
        }
    }

    fn unconstrain(&self, popup: &PopupSurface) {
        let Ok(root) = find_popup_root_surface(&PopupKind::Xdg(popup.clone())) else {
            return;
        };
        let Some(window) = self.window_for(&root) else {
            return;
        };
        let Some(screen) = self
            .output_of(&window)
            .and_then(|o| self.space.output_geometry(&o))
        else {
            return;
        };
        let Some(place) = self.space.element_location(&window) else {
            return;
        };
        let mut target = screen;
        target.loc -= place;
        target.loc -= get_popup_toplevel_coords(&PopupKind::Xdg(popup.clone()));
        popup.with_pending_state(|state| {
            state.geometry = state.positioner.get_unconstrained_geometry(target);
        });
    }

    fn client_grab(&self, surface: &WlSurface, serial: Serial) -> Option<GrabStartData<State>> {
        let pointer = self.seat.get_pointer()?;
        if !pointer.has_grab(serial) {
            return None;
        }
        let start = pointer.grab_start_data()?;
        let same = start
            .focus
            .as_ref()
            .is_some_and(|(focus, _)| focus.id().same_client_as(&surface.id()));
        same.then_some(start)
    }

    fn list_names(&self, surface: &ToplevelSurface) {
        let Some(window) = self.window_for(surface.wl_surface()) else {
            return;
        };
        let (title, app_id) = compositor::with_states(surface.wl_surface(), |states| {
            states
                .data_map
                .get::<XdgToplevelSurfaceData>()
                .and_then(|data| {
                    data.lock()
                        .ok()
                        .map(|data| (data.title.clone(), data.app_id.clone()))
                })
                .unwrap_or_default()
        });
        memory(&window, |m| {
            if let Some(handle) = &m.listed {
                handle.send_title(&title.unwrap_or_default());
                handle.send_app_id(&app_id.unwrap_or_default());
                handle.send_done();
            }
        });
    }
}

impl XdgShellHandler for State {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg_shell_state
    }

    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        let drawn_on = surface.wl_surface().clone();
        let window = Window::new_wayland_window(surface);
        if drawn_on
            .client()
            .as_ref()
            .is_some_and(crate::trust::installer)
        {
            memory(&window, |m| {
                m.installer = true;
                m.fullscreen = true;
            });
            self.close_switcher();
            self.close_launcher();
            self.close_cards();
            self.close_overview();
        } else {
            let handle = self.foreign_toplevel_state.new_toplevel::<Self>("", "");
            memory(&window, |m| m.listed = Some(handle));
        }
        // Most programs take their picture away before closing: it is kept just before that.
        compositor::add_pre_commit_hook::<Self, _>(&drawn_on, |state, _, surface| {
            let going = compositor::with_states(surface, |states| {
                let mut attributes = states.cached_state.get::<SurfaceAttributes>();
                matches!(attributes.pending().buffer, Some(BufferAssignment::Removed))
            });
            if going && let Some(window) = state.window_for(surface) {
                state.leave_ghost(&window);
            }
        });
        self.pending.push(window);
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        let Some(window) = self.window_for(surface.wl_surface()) else {
            return;
        };
        if let Some(handle) = memory(&window, |m| m.listed.take()) {
            handle.send_closed();
        }
        self.forget_overview_mark(&window);
        self.switcher_remove(&window);
        self.reflow_overview(&window);
        self.leave_ghost(&window);
        self.pending.retain(|pending| *pending != window);
        self.space.unmap_elem(&window);
        self.workspaces.retain(|(parked, _)| *parked != window);
        self.minimized.retain(|(parked, _)| *parked != window);
        self.focus_topmost();
    }

    fn title_changed(&mut self, surface: ToplevelSurface) {
        self.list_names(&surface);
    }

    fn app_id_changed(&mut self, surface: ToplevelSurface) {
        self.list_names(&surface);
    }

    fn new_popup(&mut self, surface: PopupSurface, positioner: PositionerState) {
        surface.with_pending_state(|state| {
            state.geometry = positioner.get_geometry();
            state.positioner = positioner;
        });
        self.unconstrain(&surface);
        if let Err(error) = self.popups.track_popup(PopupKind::Xdg(surface)) {
            tracing::warn!(?error, "could not follow a menu");
        }
    }

    fn reposition_request(
        &mut self,
        surface: PopupSurface,
        positioner: PositionerState,
        token: u32,
    ) {
        surface.with_pending_state(|state| {
            state.geometry = positioner.get_geometry();
            state.positioner = positioner;
        });
        self.unconstrain(&surface);
        surface.send_repositioned(token);
    }

    fn popup_destroyed(&mut self, _surface: PopupSurface) {
        self.queue_redraw();
    }

    /// An open menu takes the keyboard and closes when a click lands elsewhere.
    fn grab(&mut self, surface: PopupSurface, seat: WlSeat, serial: Serial) {
        let Some(seat) = Seat::<State>::from_resource(&seat) else {
            return;
        };
        // A menu of a program behind the lock must not take what is typed.
        if self.lock.locked {
            return;
        }
        let kind = PopupKind::Xdg(surface);
        let Ok(root) = find_popup_root_surface(&kind) else {
            return;
        };
        let Ok(mut grab) = self.popups.grab_popup(root, kind, &seat, serial) else {
            return;
        };
        if let Some(keyboard) = seat.get_keyboard() {
            if keyboard.is_grabbed()
                && !(keyboard.has_grab(serial)
                    || keyboard.has_grab(grab.previous_serial().unwrap_or(serial)))
            {
                grab.ungrab(PopupUngrabStrategy::All);
                return;
            }
            keyboard.set_focus(self, grab.current_grab(), serial);
            keyboard.set_grab(self, PopupKeyboardGrab::new(&grab), serial);
        }
        if let Some(pointer) = seat.get_pointer() {
            if pointer.is_grabbed()
                && !(pointer.has_grab(serial)
                    || pointer.has_grab(grab.previous_serial().unwrap_or_else(|| grab.serial())))
            {
                grab.ungrab(PopupUngrabStrategy::All);
                return;
            }
            pointer.set_grab(self, PopupPointerGrab::new(&grab), serial, Focus::Keep);
        }
    }

    fn move_request(&mut self, surface: ToplevelSurface, _seat: WlSeat, serial: Serial) {
        if let Some(start) = self.client_grab(surface.wl_surface(), serial)
            && let Some(window) = self.window_for(surface.wl_surface())
        {
            self.drag_move(window, start);
        }
    }

    fn resize_request(
        &mut self,
        surface: ToplevelSurface,
        _seat: WlSeat,
        serial: Serial,
        edge: xdg_toplevel::ResizeEdge,
    ) {
        use xdg_toplevel::ResizeEdge as E;
        if let Some(start) = self.client_grab(surface.wl_surface(), serial)
            && let Some(window) = self.window_for(surface.wl_surface())
        {
            let edges = Edges {
                top: matches!(edge, E::Top | E::TopLeft | E::TopRight),
                bottom: matches!(edge, E::Bottom | E::BottomLeft | E::BottomRight),
                left: matches!(edge, E::Left | E::TopLeft | E::BottomLeft),
                right: matches!(edge, E::Right | E::TopRight | E::BottomRight),
            };
            self.drag_resize(window, edges, start);
        }
    }

    fn minimize_request(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_for(surface.wl_surface()) {
            self.minimize(&window);
        }
    }

    fn maximize_request(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_for(surface.wl_surface())
            && !crate::windows::installer(&window)
        {
            if self.pending.contains(&window) {
                memory(&window, |m| m.snap = Some(Snap::Maximized));
            } else {
                self.snap(&window, Snap::Maximized);
            }
        }
        // The protocol asks for a configure in every case.
        if surface.is_initial_configure_sent() {
            surface.send_configure();
        }
    }

    fn unmaximize_request(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_for(surface.wl_surface()) {
            self.restore(&window);
        }
    }

    fn fullscreen_request(&mut self, surface: ToplevelSurface, _output: Option<WlOutput>) {
        if let Some(window) = self.window_for(surface.wl_surface()) {
            if self.pending.contains(&window) {
                memory(&window, |m| m.fullscreen = true);
            } else {
                self.set_fullscreen(&window, true);
            }
        }
        if surface.is_initial_configure_sent() {
            surface.send_configure();
        }
    }

    fn unfullscreen_request(&mut self, surface: ToplevelSurface) {
        if let Some(window) = self.window_for(surface.wl_surface()) {
            self.set_fullscreen(&window, false);
        }
    }
}

// Programs draw their own title bar until the engine has Nodalia's.
impl XdgDecorationHandler for State {
    fn new_decoration(&mut self, toplevel: ToplevelSurface) {
        toplevel.with_pending_state(|state| state.decoration_mode = Some(Decoration::ClientSide));
    }

    fn request_mode(&mut self, toplevel: ToplevelSurface, _mode: Decoration) {
        self.new_decoration(toplevel.clone());
        if toplevel.is_initial_configure_sent() {
            toplevel.send_pending_configure();
        }
    }

    fn unset_mode(&mut self, toplevel: ToplevelSurface) {
        self.request_mode(toplevel, Decoration::ClientSide);
    }

    fn decoration_destroyed(&mut self, _toplevel: ToplevelSurface) {}
}

impl WlrLayerShellHandler for State {
    fn shell_state(&mut self) -> &mut WlrLayerShellState {
        &mut self.layer_shell_state
    }

    fn new_layer_surface(
        &mut self,
        surface: WlrLayerSurface,
        output: Option<WlOutput>,
        _layer: Layer,
        namespace: String,
    ) {
        let output = output
            .as_ref()
            .and_then(Output::from_resource)
            // What names no screen opens where the pointer is.
            .or_else(|| self.pointer_output())
            .or_else(|| self.space.outputs().next().cloned());
        let Some(output) = output else { return };
        // Asking for a view while it is open closes it, and one view puts the other away.
        if namespace == launcher::NAMESPACE || launcher::CARDS.contains(&namespace.as_str()) {
            if self.close_view(&namespace) {
                surface.send_close();
                return;
            }
            self.close_launcher();
            self.close_cards();
            self.close_overview();
        }
        if let Err(error) =
            layer_map_for_output(&output).map_layer(&LayerSurface::new(surface, namespace))
        {
            tracing::warn!(?error, "could not place a bar");
        }
    }

    fn layer_destroyed(&mut self, surface: WlrLayerSurface) {
        let outputs: Vec<Output> = self.space.outputs().cloned().collect();
        for output in outputs {
            let mut map = layer_map_for_output(&output);
            let found = map
                .layers()
                .find(|layer| layer.layer_surface() == &surface)
                .cloned();
            if let Some(layer) = found {
                map.unmap_layer(&layer);
                drop(map);
                self.fit_snapped(&output);
                self.focus_topmost();
            }
        }
    }
}

// The cursor-shape protocol can be used by both pointers and tablet tools.
impl smithay::input::tablet::TabletSeatHandler for State {
    type ToolFocus = WlSurface;
}

impl SeatHandler for State {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;

    fn seat_state(&mut self) -> &mut SeatState<State> {
        &mut self.seat_state
    }

    fn cursor_image(&mut self, _seat: &Seat<Self>, image: CursorImageStatus) {
        self.cursor = image;
        self.queue_redraw();
    }

    fn focus_changed(&mut self, seat: &Seat<Self>, focused: Option<&WlSurface>) {
        let client = focused.and_then(|s| self.display_handle.get_client(s.id()).ok());
        set_data_device_focus(&self.display_handle, seat, client.clone());
        set_primary_focus(&self.display_handle, seat, client);
    }
}

impl PointerConstraintsHandler for State {
    fn new_constraint(&mut self, surface: &WlSurface, pointer: &PointerHandle<Self>) {
        // At once if the pointer is already there, otherwise when it arrives.
        if pointer.current_focus().as_ref() == Some(surface) {
            with_pointer_constraint(surface, pointer, |constraint| {
                if let Some(constraint) = constraint {
                    constraint.activate();
                }
            });
        }
    }
}

impl SelectionHandler for State {
    type SelectionUserData = ();
}

impl DataDeviceHandler for State {
    fn data_device_state(&mut self) -> &mut DataDeviceState {
        &mut self.data_device_state
    }
}

/// How the shell reads and puts the clipboard with no window of its own.
impl DataControlHandler for State {
    fn data_control_state(&mut self) -> &mut DataControlState {
        &mut self.data_control_state
    }
}

impl PrimarySelectionHandler for State {
    fn primary_selection_state(&mut self) -> &mut PrimarySelectionState {
        &mut self.primary_selection_state
    }
}

impl DndGrabHandler for State {}
impl WaylandDndGrabHandler for State {
    fn dnd_requested<S: Source>(
        &mut self,
        source: S,
        _icon: Option<WlSurface>,
        seat: Seat<Self>,
        serial: Serial,
        kind: GrabType,
    ) {
        let start = seat
            .get_pointer()
            .and_then(|p| p.grab_start_data().map(|start| (p, start)));
        match (kind, start) {
            (GrabType::Pointer, Some((pointer, start))) => {
                let grab = DnDGrab::new_pointer(&self.display_handle, start, source, seat);
                pointer.set_grab(self, grab, serial, Focus::Keep);
            }
            // No touch screens yet.
            _ => source.cancel(),
        }
    }
}

impl OutputHandler for State {}

impl BufferHandler for State {
    fn buffer_destroyed(&mut self, _buffer: &WlBuffer) {}
}

impl ShmHandler for State {
    fn shm_state(&self) -> &ShmState {
        &self.shm_state
    }
}

impl DmabufHandler for State {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.dmabuf_state
    }

    fn dmabuf_imported(
        &mut self,
        _global: &DmabufGlobal,
        dmabuf: Dmabuf,
        notifier: ImportNotifier,
    ) {
        let imported = self
            .backend
            .as_mut()
            .is_some_and(|backend| backend.renderer().import_dmabuf(&dmabuf, None).is_ok());
        if imported {
            let _ = notifier.successful::<State>();
        } else {
            notifier.failed();
        }
    }
}

impl State {
    // Smithay only sends an event when the preferred scale changes. Include
    // popups and subsurfaces so menus follow the same output as the window.
    pub fn refresh_window_scale(&self, window: &Window) {
        if let Some(output) = self.output_of(window) {
            let scale = output.current_scale().fractional_scale();
            window.with_surfaces(|_, states| {
                with_fractional_scale(states, |s| s.set_preferred_scale(scale));
            });
        }
    }

    pub fn refresh_output_scales(&self) {
        for window in self.space.elements() {
            self.refresh_window_scale(window);
        }
        for output in self.space.outputs() {
            let scale = output.current_scale().fractional_scale();
            for layer in layer_map_for_output(output).layers() {
                layer.with_surfaces(|_, states| {
                    with_fractional_scale(states, |s| s.set_preferred_scale(scale));
                });
            }
        }
    }
}

impl FractionalScaleHandler for State {
    fn new_fractional_scale(&mut self, surface: WlSurface) {
        let mut root = surface.clone();
        while let Some(parent) = compositor::get_parent(&root) {
            root = parent;
        }
        let assigned = self
            .window_for(&root)
            .and_then(|w| self.output_of(&w))
            .or_else(|| {
                self.space
                    .outputs()
                    .find(|output| {
                        layer_map_for_output(output)
                            .layer_for_surface(&root, WindowSurfaceType::TOPLEVEL)
                            .is_some()
                    })
                    .cloned()
            });
        let Some(output) = assigned
            .or_else(|| self.pointer_output())
            .or_else(|| self.space.outputs().next().cloned())
        else {
            return;
        };
        let scale = output.current_scale().fractional_scale();
        compositor::with_states(&surface, |states| {
            with_fractional_scale(states, |fractional| fractional.set_preferred_scale(scale));
        });
    }
}

impl XdgActivationHandler for State {
    fn activation_state(&mut self) -> &mut XdgActivationState {
        &mut self.xdg_activation_state
    }

    fn request_activation(
        &mut self,
        _token: XdgActivationToken,
        data: XdgActivationTokenData,
        surface: WlSurface,
    ) {
        // Only a request that follows a recent key or click may take the keyboard.
        if data.timestamp.elapsed().as_secs() < 10
            && data.serial.is_some()
            && let Some(window) = self.window_for(&surface)
            && !self.pending.contains(&window)
        {
            self.close_overview();
            self.focus(Some(&window));
        }
    }
}

impl ForeignToplevelListHandler for State {
    fn foreign_toplevel_list_state(&mut self) -> &mut ForeignToplevelListState {
        &mut self.foreign_toplevel_state
    }
}

smithay::delegate_dispatch2!(State);
