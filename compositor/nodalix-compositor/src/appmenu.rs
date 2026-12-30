// SPDX-License-Identifier: GPL-3.0-or-later
//! What the menu bar needs about the window in use: where its program keeps its menus. GTK
//! programs tell it through GTK's own Wayland protocol; the engine passes it on to the bar.

/// Where a GTK program keeps its menus on the bus, as it told them for one of its windows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GtkMenus {
    pub application_id: Option<String>,
    pub app_menu_path: Option<String>,
    pub menubar_path: Option<String>,
    pub window_object_path: Option<String>,
    pub application_object_path: Option<String>,
    pub unique_bus_name: Option<String>,
}

use std::sync::Mutex;

use smithay::{
    reexports::{
        wayland_protocols::xdg::shell::server::xdg_toplevel::State as Toplevel,
        wayland_server::{
            Client, DataInit, DisplayHandle, New, Resource, backend::ClientId,
            protocol::wl_surface::WlSurface,
        },
    },
    wayland::{Dispatch2, GlobalDispatch2, compositor},
};

use crate::{State, trust};

use self::protocol::{
    gtk::{
        gtk_shell1::{self, GtkShell1},
        gtk_surface1::{self, GtkSurface1},
    },
    nodalix::nodalix_app_menu_v1::{self, NodalixAppMenuV1},
};

/// The server side of the two protocols, written out from their descriptions.
#[allow(
    dead_code,
    non_camel_case_types,
    non_upper_case_globals,
    non_snake_case
)]
#[allow(
    unused_imports,
    unused_unsafe,
    unused_variables,
    missing_docs,
    clippy::all
)]
mod protocol {
    pub mod gtk {
        use smithay::reexports::wayland_server::{self, backend as wayland_backend, protocol::*};

        pub mod __interfaces {
            use smithay::reexports::wayland_server::{
                backend as wayland_backend, protocol::__interfaces::*,
            };
            wayland_scanner::generate_interfaces!("../protocols/gtk-shell.xml");
        }
        use self::__interfaces::*;

        wayland_scanner::generate_server_code!("../protocols/gtk-shell.xml");
    }

    pub mod nodalix {
        use smithay::reexports::wayland_server::{self, backend as wayland_backend};

        pub mod __interfaces {
            use smithay::reexports::wayland_server::backend as wayland_backend;
            wayland_scanner::generate_interfaces!("../protocols/nodalix-app-menu-v1.xml");
        }
        use self::__interfaces::*;

        wayland_scanner::generate_server_code!("../protocols/nodalix-app-menu-v1.xml");
    }
}

/// GTK's protocol up to here: from the next version on it would leave to the engine what a
/// double click on a title bar does.
const GTK_VERSION: u32 = 4;
/// GTK's two capabilities that say the shell shows the menus, as the bits it reads.
const SHOWS_MENUS: u32 = 0b11;

/// Those who take part, and what the bar was last told.
#[derive(Default)]
pub struct AppMenus {
    shells: Vec<GtkShell1>,
    bars: Vec<NodalixAppMenuV1>,
    /// The bars that show the programs' own menus.
    showing: Vec<NodalixAppMenuV1>,
    told: Vec<(String, String)>,
}

impl AppMenus {
    /// GTK programs hide their own menu bar while there is a bar to show it instead.
    fn capabilities(&self) -> u32 {
        if self.showing.is_empty() {
            0
        } else {
            SHOWS_MENUS
        }
    }

    fn say_capabilities(&self) {
        for shell in &self.shells {
            shell.capabilities(self.capabilities());
        }
    }
}

pub struct ShellGlobal;

pub struct Shell;

/// GTK's part of one surface.
pub struct Surface(WlSurface);

pub struct BarGlobal;

pub struct Bar;

pub fn announce_global(display: &DisplayHandle) {
    display.create_global::<State, GtkShell1, _>(GTK_VERSION, ShellGlobal);
    display.create_global::<State, NodalixAppMenuV1, _>(1, BarGlobal);
}

/// The properties the menu reader looks for, those GNOME Shell's menu bar gives it. `pid` is
/// left out when the window's process is not the program's own.
pub fn properties(
    window: u32,
    app_id: &str,
    pid: Option<i32>,
    gtk: Option<&GtkMenus>,
) -> Vec<(String, String)> {
    let name = if app_id.is_empty() { "window" } else { app_id };
    let mut told = vec![
        ("nodalix_window_id".to_owned(), format!("{name}:{window}")),
        ("appName".to_owned(), app_id.to_owned()),
        // No window here has an X11 number the reader could look up.
        ("xid".to_owned(), "0".to_owned()),
    ];
    if let Some(pid) = pid {
        told.push(("pid".to_owned(), pid.to_string()));
    }
    if let Some(gtk) = gtk {
        let said = [
            ("gtk_application_id", &gtk.application_id),
            ("gtk_app_menu_object_path", &gtk.app_menu_path),
            ("gtk_menubar_object_path", &gtk.menubar_path),
            ("gtk_window_object_path", &gtk.window_object_path),
            ("gtk_application_object_path", &gtk.application_object_path),
            ("gtk_unique_bus_name", &gtk.unique_bus_name),
        ];
        for (key, value) in said {
            if let Some(value) = value {
                told.push((key.to_owned(), value.clone()));
            }
        }
    }
    told
}

fn send(bar: &NodalixAppMenuV1, told: &[(String, String)]) {
    for (key, value) in told {
        bar.property(key.clone(), value.clone());
    }
    bar.done();
}

impl State {
    fn window_in_use(&self) -> Vec<(String, String)> {
        let in_use = self.space.elements().find_map(|window| {
            let toplevel = window.toplevel()?;
            toplevel
                .with_pending_state(|state| state.states.contains(Toplevel::Activated))
                .then_some(toplevel)
        });
        let Some(toplevel) = in_use else {
            return Vec::new();
        };
        let surface = toplevel.wl_surface();
        let (app_id, gtk) = compositor::with_states(surface, |states| {
            let app_id = states
                .data_map
                .get::<smithay::wayland::shell::xdg::XdgToplevelSurfaceData>()
                .and_then(|data| data.lock().ok().and_then(|data| data.app_id.clone()));
            let gtk = states
                .data_map
                .get::<Mutex<GtkMenus>>()
                .and_then(|menus| menus.lock().ok().map(|menus| menus.clone()));
            (app_id.unwrap_or_default(), gtk)
        });
        // X11 programs' windows are all made by the one that serves them.
        let server = self.x11.as_ref().and_then(|x11| x11.pid());
        let pid = surface
            .client()
            .and_then(|client| client.get_credentials(&self.display_handle).ok())
            .map(|credentials| credentials.pid)
            .filter(|&pid| server.is_none_or(|server| i64::from(pid) != i64::from(server)));
        properties(surface.id().protocol_id(), &app_id, pid, gtk.as_ref())
    }

    /// Tells the bar about the window in use when it has changed.
    pub fn refresh_app_menu(&mut self) {
        if self.app_menus.bars.is_empty() {
            return;
        }
        let now = self.window_in_use();
        if now == self.app_menus.told {
            return;
        }
        for bar in &self.app_menus.bars {
            send(bar, &now);
        }
        self.app_menus.told = now;
    }
}

impl GlobalDispatch2<GtkShell1, State> for ShellGlobal {
    fn bind(
        &self,
        state: &mut State,
        _display: &DisplayHandle,
        _client: &Client,
        resource: New<GtkShell1>,
        data_init: &mut DataInit<'_, State>,
    ) {
        let shell = data_init.init(resource, Shell);
        shell.capabilities(state.app_menus.capabilities());
        state.app_menus.shells.push(shell);
    }
}

impl Dispatch2<GtkShell1, State> for Shell {
    fn request(
        &self,
        _state: &mut State,
        _client: &Client,
        _resource: &GtkShell1,
        request: gtk_shell1::Request,
        _display: &DisplayHandle,
        data_init: &mut DataInit<'_, State>,
    ) {
        // Start-up notices and the bell are left alone.
        if let gtk_shell1::Request::GetGtkSurface {
            gtk_surface,
            surface,
        } = request
        {
            data_init.init(gtk_surface, Surface(surface));
        }
    }

    fn destroyed(&self, state: &mut State, _client: ClientId, resource: &GtkShell1) {
        state.app_menus.shells.retain(|known| known != resource);
    }
}

impl Dispatch2<GtkSurface1, State> for Surface {
    fn request(
        &self,
        _state: &mut State,
        _client: &Client,
        _resource: &GtkSurface1,
        request: gtk_surface1::Request,
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, State>,
    ) {
        let gtk_surface1::Request::SetDbusProperties {
            application_id,
            app_menu_path,
            menubar_path,
            window_object_path,
            application_object_path,
            unique_bus_name,
        } = request
        else {
            return;
        };
        if !self.0.is_alive() {
            return;
        }
        let said = GtkMenus {
            application_id,
            app_menu_path,
            menubar_path,
            window_object_path,
            application_object_path,
            unique_bus_name,
        };
        compositor::with_states(&self.0, |states| {
            states
                .data_map
                .insert_if_missing_threadsafe(|| Mutex::new(GtkMenus::default()));
            if let Some(menus) = states.data_map.get::<Mutex<GtkMenus>>()
                && let Ok(mut menus) = menus.lock()
            {
                *menus = said;
            }
        });
    }
}

impl GlobalDispatch2<NodalixAppMenuV1, State> for BarGlobal {
    fn can_view(&self, client: &Client) -> bool {
        trust::of_the_shell(client)
    }

    fn bind(
        &self,
        state: &mut State,
        _display: &DisplayHandle,
        _client: &Client,
        resource: New<NodalixAppMenuV1>,
        data_init: &mut DataInit<'_, State>,
    ) {
        let bar = data_init.init(resource, Bar);
        state.app_menus.told = state.window_in_use();
        send(&bar, &state.app_menus.told);
        state.app_menus.bars.push(bar);
    }
}

impl Dispatch2<NodalixAppMenuV1, State> for Bar {
    fn request(
        &self,
        state: &mut State,
        _client: &Client,
        resource: &NodalixAppMenuV1,
        request: nodalix_app_menu_v1::Request,
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, State>,
    ) {
        if let nodalix_app_menu_v1::Request::ShowsMenus = request {
            state.app_menus.showing.push(resource.clone());
            state.app_menus.say_capabilities();
        }
    }

    fn destroyed(&self, state: &mut State, _client: ClientId, resource: &NodalixAppMenuV1) {
        state.app_menus.bars.retain(|known| known != resource);
        state.app_menus.showing.retain(|known| known != resource);
        state.app_menus.say_capabilities();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).into(), (*value).into()))
            .collect()
    }

    #[test]
    fn a_window_is_told_by_its_program_and_process() {
        assert_eq!(
            properties(7, "org.kde.kate", Some(42), None),
            told(&[
                ("nodalix_window_id", "org.kde.kate:7"),
                ("appName", "org.kde.kate"),
                ("xid", "0"),
                ("pid", "42"),
            ])
        );
        // A window that names no program, from a process that is not its program's.
        assert_eq!(
            properties(7, "", None, None),
            told(&[
                ("nodalix_window_id", "window:7"),
                ("appName", ""),
                ("xid", "0")
            ])
        );
    }

    #[test]
    fn what_a_gtk_program_said_goes_with_it() {
        let menus = GtkMenus {
            unique_bus_name: Some(":1.5".into()),
            menubar_path: Some("/org/gnome/gedit/menus/menubar".into()),
            ..GtkMenus::default()
        };
        assert_eq!(
            properties(1, "gedit", None, Some(&menus))[3..],
            told(&[
                ("gtk_menubar_object_path", "/org/gnome/gedit/menus/menubar"),
                ("gtk_unique_bus_name", ":1.5"),
            ])
        );
    }
}
