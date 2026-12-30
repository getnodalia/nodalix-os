// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the window in use keeps its menus, as the engine tells the bar.

use smithay_client_toolkit::{
    dispatch2::Dispatch2,
    reexports::client::{Connection, QueueHandle, globals::GlobalList},
};

use crate::host::{App, Host};

pub use self::protocol::nodalix_app_menu_v1::{self, NodalixAppMenuV1};

/// The client side of the protocol, written out from its description.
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
    use smithay_client_toolkit::reexports::client as wayland_client;
    use wayland_client::protocol::*;

    pub mod __interfaces {
        use smithay_client_toolkit::reexports::client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("../protocols/nodalix-app-menu-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_client_code!("../protocols/nodalix-app-menu-v1.xml");
}

pub struct Data;

/// What the engine has told about the window in use.
#[derive(Default)]
pub struct AppMenu {
    next: Vec<(String, String)>,
    window: Vec<(String, String)>,
}

/// A part of the shell that follows the window in use.
pub trait HasAppMenu: App {
    fn app_menu(&mut self) -> &mut AppMenu;
    /// The window in use is another, or has said something new about its menus.
    fn window_changed(&mut self);
}

impl AppMenu {
    /// Asks to be told. A compositor other than Nodalix's just tells nothing. With
    /// `shows_menus`, programs are told they need not show their own.
    pub fn bind<A: HasAppMenu>(
        globals: &GlobalList,
        queue: &QueueHandle<Host<A>>,
        shows_menus: bool,
    ) -> Self {
        let bound: Result<NodalixAppMenuV1, _> = globals.bind(queue, 1..=1, Data);
        match bound {
            Ok(engine) if shows_menus => engine.shows_menus(),
            Ok(_) => {}
            Err(error) => tracing::warn!(%error, "the windows do not say where their menus are"),
        }
        Self::default()
    }

    /// The properties of the window in use; none if no window is.
    pub fn window(&self) -> &[(String, String)] {
        &self.window
    }
}

impl<A: HasAppMenu> Dispatch2<NodalixAppMenuV1, Host<A>> for Data {
    fn event(
        &self,
        host: &mut Host<A>,
        _: &NodalixAppMenuV1,
        event: nodalix_app_menu_v1::Event,
        _: &Connection,
        _: &QueueHandle<Host<A>>,
    ) {
        let menu = host.app.app_menu();
        match event {
            nodalix_app_menu_v1::Event::Property { key, value } => menu.next.push((key, value)),
            nodalix_app_menu_v1::Event::Done => {
                menu.window = std::mem::take(&mut menu.next);
                host.app.window_changed();
                host.redraw();
            }
        }
    }
}
