// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodalix's window engine. For now it runs as a window inside another desktop, so it can
//! be tried without leaving the session.

mod binds;
mod geometry;
mod grabs;
mod handlers;
mod input;
mod keyboard;
mod launcher;
mod state;
mod toplevels;
mod windows;
mod winit;
mod workspace_protocol;
mod workspaces;

use smithay::reexports::{calloop::EventLoop, wayland_server::Display};

pub use crate::state::State;

const USAGE: &str = "nodalix-compositor [--spawn PROGRAM]...\n\
  Opens Nodalix's window engine in a window of the current desktop.\n\
  --spawn PROGRAM  start a program inside it (may be repeated)\n\n\
  Shortcuts use Alt here (Super in a real session):\n\
  Alt+Return terminal, Alt+Q close, Alt+Left/Right half, Alt+Up maximise,\n\
  Alt+Down restore, Alt+F full screen, Alt+Tab next window, Alt+Shift+E leave.\n\
  Alt+drag moves a window and Alt+right drag resizes it.";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut spawn = Vec::new();
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--spawn" => spawn.push(arguments.next().ok_or("--spawn needs a program")?),
            "--help" | "-h" => {
                println!("{USAGE}");
                return Ok(());
            }
            other => return Err(format!("unknown argument {other}\n\n{USAGE}").into()),
        }
    }

    let filter =
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let mut event_loop: EventLoop<State> = EventLoop::try_new()?;
    let display: Display<State> = Display::new()?;
    let mut state = State::new(&mut event_loop, display)?;
    winit::init(&mut event_loop, &mut state)?;

    tracing::info!(socket = %state.socket_name.to_string_lossy(), "window engine ready");
    for program in &spawn {
        state.spawn(program);
    }

    event_loop.run(None, &mut state, |state| {
        state.space.refresh();
        state.popups.cleanup();
        state.refresh_workspaces();
        state.refresh_toplevels();
        if let Err(error) = state.display_handle.flush_clients() {
            tracing::warn!(%error, "could not send events to the programs");
        }
    })?;
    Ok(())
}
