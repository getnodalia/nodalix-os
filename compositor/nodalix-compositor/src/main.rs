// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodalix's window engine. It runs on the real screens or, so it can be tried without
//! leaving the session, as a window inside another desktop.

mod accent;
mod anim;
mod binds;
mod buffers;
mod capture;
mod cursor;
mod dock;
mod draw;
mod edge;
mod frost;
mod geometry;
mod ghost;
mod grabs;
mod handlers;
mod idle;
mod input;
mod keyboard;
mod launcher;
mod lock;
mod media;
mod mosaic;
mod multitasking;
mod overview;
mod pace;
mod power;
mod render;
mod screens;
mod state;
mod switcher;
mod tiling;
mod toplevels;
mod trust;
mod tty;
mod wallpaper;
mod windows;
mod winit;
mod workspace_protocol;
mod workspaces;
mod x11;

use smithay::reexports::{calloop::EventLoop, wayland_server::Display};

pub use crate::state::State;

const USAGE: &str = "nodalix-compositor [--nested | --session] [--spawn PROGRAM]...\n\
  Nodalix's window engine. From a text console it takes the screens, the keyboard and the\n\
  mouse; inside a desktop it opens in a window of it.\n\
  --nested         open in a window of the current desktop\n\
  --session        take the real screens\n\
  --spawn PROGRAM  start a program inside it (may be repeated)\n\n\
  Shortcuts use Super on the real screens and Alt in a window:\n\
  Return terminal, Space applications, Q close, Left/Right half, Up maximise,\n\
  Down restore, Shift+Up/Down quarter, Shift+Left/Right cycle thirds, F full screen,\n\
  Tab next window, T automatic tiling, Shift+Space float a tile, Shift+E leave.\n\
  In a session use Super+1 to 9 for desktops, add Ctrl to send a window, Super+0 to return.\n\
  Super+Alt+arrow focuses a neighbouring tile, add Shift to exchange positions.\n\
  Drag to the top, then down to choose a layout.\n\
  Dragging with the key held moves a window, with the right button it resizes it.";

/// The parts of the shell that are always there.
const SHELL: [&str; 5] = [
    "nodalix-idle",
    "nodalix-panel",
    "nodalix-dock",
    "nodalix-notifications",
    "nodalix-polkit",
];

/// A part of the shell, if it was built next to the engine.
fn beside(name: &str) -> Option<String> {
    let path = std::env::current_exe().ok()?.with_file_name(name);
    path.is_file().then(|| path.to_str().map(String::from))?
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut spawn = Vec::new();
    // Inside a desktop there is one of these to open a window on.
    let mut nested =
        std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("DISPLAY").is_some();
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--nested" => nested = true,
            "--session" => nested = false,
            "--spawn" => spawn.push(arguments.next().ok_or("--spawn needs a program")?),
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            other => return Err(format!("unknown argument {other}\n\n{USAGE}").into()),
        }
    }
    // On the real screens there would be nothing to see without the shell.
    if !nested {
        let missing: Vec<String> = SHELL
            .into_iter()
            .filter(|part| !spawn.iter().any(|program| program.ends_with(part)))
            .filter_map(beside)
            .collect();
        spawn.splice(0..0, missing);
    }

    let filter =
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let mut event_loop: EventLoop<State> = EventLoop::try_new()?;
    let display: Display<State> = Display::new()?;
    let mut state = State::new(&mut event_loop, display)?;
    if nested {
        winit::init(&mut event_loop, &mut state)?;
    } else {
        tty::init(&mut event_loop, &mut state)?;
    }

    let _accent = accent::follow(&mut state);
    x11::init(&mut state, &event_loop.handle());
    // A login manager sets DesktopNames. Only a native graphical login owns
    // activation for its session. Nested windows and TTY trials leave it alone.
    if !nested
        && std::env::var("XDG_CURRENT_DESKTOP")
            .is_ok_and(|desktop| desktop.split(':').any(|name| name == "Nodalix"))
    {
        let display = state.x11.as_ref().map(|x11| x11.name()).unwrap_or_default();
        let mut activation = std::process::Command::new("dbus-update-activation-environment");
        if let Some(state::Backend::Session(session)) = &state.backend {
            session.configure_cursor(&mut activation);
        }
        let exported = activation
            .args([
                "--systemd",
                "XCURSOR_THEME",
                "XCURSOR_PATH",
                "XCURSOR_SIZE",
                "WAYLAND_DISPLAY",
                "DISPLAY",
                "XDG_CURRENT_DESKTOP",
                "XDG_SESSION_TYPE",
            ])
            .env("WAYLAND_DISPLAY", &state.socket_name)
            .env("DISPLAY", display)
            .env("XDG_CURRENT_DESKTOP", "Nodalix")
            .env("XDG_SESSION_TYPE", "wayland")
            .status();
        if !exported.is_ok_and(|status| status.success()) {
            tracing::warn!("could not publish the Wayland display to session services");
        }
    }
    let size = state.largest_screen();
    multitasking::init(&mut state, !nested);
    wallpaper::init(&mut state, &event_loop.handle(), size);

    tracing::info!(socket = %state.socket_name.to_string_lossy(), "window engine ready");
    // There is no GNOME autostart manager in this session. Expose the
    // selected artwork to sandboxed clients without blocking the first frame.
    if !nested && std::path::Path::new(cursor::SYNC).is_file() {
        state.spawn(cursor::SYNC);
    }
    for program in &spawn {
        state.spawn(program);
    }

    event_loop.run(None, &mut state, |state| {
        state.space.refresh();
        state.popups.cleanup();
        state.refresh_multitasking();
        state.retile();
        state.refresh_dock();
        state.refresh_lock();
        state.refresh_switcher();
        state.refresh_idle();
        state.refresh_workspaces();
        state.refresh_toplevels();
        state.draw_pending();
        if let Err(error) = state.display_handle.flush_clients() {
            tracing::warn!(%error, "could not send events to the programs");
        }
    })?;
    Ok(())
}
