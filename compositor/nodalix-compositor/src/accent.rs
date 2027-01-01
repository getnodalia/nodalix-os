// SPDX-License-Identifier: GPL-3.0-or-later
//! Keep the accent of overview, the switcher and snap previews in memory.
use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
};

use crate::State;
use nodalix_accent::Tone;
use smithay::reexports::calloop::channel;

const INTERFACE: &str = "org.gnome.desktop.interface";

pub struct Monitor(Child);

impl Drop for Monitor {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub fn follow(state: &mut State) -> Option<Monitor> {
    let child = Command::new("gsettings")
        .args(["monitor", INTERFACE, "accent-color"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn();
    if let Ok(result) = Command::new("gsettings")
        .args(["get", INTERFACE, "accent-color"])
        .output()
        && result.status.success()
        && let Some(tone) = Tone::from_key(
            String::from_utf8_lossy(&result.stdout)
                .trim()
                .trim_matches('\''),
        )
    {
        state.accent = tone.token();
    }

    let mut monitor = Monitor(child.ok()?);
    let out = monitor.0.stdout.take()?;
    let (send, receive) = channel::channel::<Tone>();
    state
        .loop_handle
        .insert_source(receive, |event, (), state| {
            if let channel::Event::Msg(tone) = event
                && tone.token() != state.accent
            {
                state.accent = tone.token();
                state.queue_redraw();
            }
        })
        .map_err(|error| tracing::warn!(%error, "could not watch the accent"))
        .ok()?;
    std::thread::Builder::new()
        .name("accent-watch".into())
        .spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if let Some(tone) = Tone::monitor_line(&line)
                    && send.send(tone).is_err()
                {
                    break;
                }
            }
        })
        .ok()?;
    Some(monitor)
}
