// SPDX-License-Identifier: GPL-3.0-or-later
//! What every part of Nodalix's shell shares: a layer-shell surface painted by Nodalia UI,
//! and the look.

pub mod address;
pub mod appmenu;
pub mod apps;
pub mod battery;
pub mod bluetooth;
pub mod clipboard;
pub mod dates;
pub mod devices;
pub mod gl;
pub mod host;
pub mod icons;
pub mod menu;
pub mod menu_bus;
pub mod secret;
pub mod shot;
pub mod signs;
pub mod status;
pub mod theme;
pub mod watch;
pub mod wifi;
pub mod windows;

pub use smithay_client_toolkit as toolkit;

/// Starts a view of the shell, built next to this program. The engine closes it if one is
/// already open.
pub fn open_view(name: &str) {
    open_view_with(name, &[]);
}

/// Starts a view of the shell that is told something on the way.
pub fn open_view_with(name: &str, arguments: &[String]) {
    let beside = std::env::current_exe().map(|own| own.with_file_name(name));
    let child =
        beside.and_then(|program| std::process::Command::new(program).args(arguments).spawn());
    match child {
        // Waiting on a thread keeps closed views from lingering as zombies.
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(error) => tracing::warn!(name, %error, "could not open"),
    }
}

/// Starts a program that lives on after whatever started it has closed.
pub fn launch(exec: &[String]) {
    use std::os::unix::process::CommandExt;
    let Some((program, arguments)) = exec.split_first() else {
        return;
    };
    let child = std::process::Command::new(program)
        .args(arguments)
        .process_group(0)
        .spawn();
    match child {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(error) => tracing::warn!(program, %error, "could not start"),
    }
}
