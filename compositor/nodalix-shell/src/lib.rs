// SPDX-License-Identifier: GPL-3.0-or-later
//! What every part of Nodalix's shell shares: a layer-shell surface painted by Nodalia UI,
//! and the look.

pub mod address;
pub mod apps;
pub mod battery;
pub mod bluetooth;
pub mod clipboard;
pub mod dates;
pub mod devices;
pub mod gl;
pub mod host;
pub mod icons;
pub mod level;
pub mod locking;
pub mod motion;
pub mod pins;
pub mod secret;
pub mod share;
pub mod shot;
pub mod signs;
pub mod spaces;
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

pub fn open_view_with(name: &str, args: &[&str]) {
    let beside = std::env::current_exe().map(|own| own.with_file_name(name));
    let child = beside.and_then(|program| {
        std::process::Command::new(program)
            .args(args)
            .stdin(std::process::Stdio::null())
            .env_remove("NODALIX_PANEL_STRIP")
            .spawn()
    });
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

/// The compositor sets this marker only in the session that owns the displays.
pub fn native_session() -> bool {
    std::env::var_os("NODALIX_SESSION").is_some()
        && std::env::var("XDG_CURRENT_DESKTOP").as_deref() == Ok("Nodalix")
}

/// Shared by Spotlight and Quick Settings. No part of a query becomes an argument.
pub fn multitasking_command() -> [String; 3] {
    ["nodalix-settings", "--page", "multitasking"].map(String::from)
}
