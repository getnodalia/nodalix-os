// SPDX-License-Identifier: GPL-3.0-or-later
//! The keys of sound, light and playback. The engine only hears them: a program of the shell
//! does what they ask and shows it.

use std::time::Duration;

use smithay::{
    input::keyboard::Keycode,
    reexports::calloop::timer::{TimeoutAction, Timer},
};

use crate::{State, binds};

/// How long a key is held before it starts to repeat, and how often it then does.
const WAIT: Duration = Duration::from_millis(400);
const STEP: Duration = Duration::from_millis(80);

impl State {
    fn indicator(&self, word: &str) {
        let program = std::env::current_exe()
            .ok()
            .map(|engine| engine.with_file_name("nodalix-osd"));
        match program.as_deref().and_then(|program| program.to_str()) {
            Some(program) => self.spawn_with(program, &[word]),
            None => tracing::warn!("nothing to answer the media keys with"),
        }
    }

    /// A media key went down.
    pub fn media_pressed(&mut self, key: Keycode, word: &'static str) {
        self.media_released();
        self.indicator(word);
        if !binds::repeats(word) {
            return;
        }
        let timer =
            self.loop_handle
                .insert_source(Timer::from_duration(WAIT), move |_, _, state| {
                    state.indicator(word);
                    TimeoutAction::ToDuration(STEP)
                });
        match timer {
            Ok(timer) => self.repeating = Some((key, timer)),
            Err(error) => tracing::warn!(%error, "the key will not repeat"),
        }
    }

    /// The repeating key was let go, or another one took over.
    pub fn media_released(&mut self) {
        if let Some((_, timer)) = self.repeating.take() {
            self.loop_handle.remove(timer);
        }
    }

    pub fn is_repeating(&self, key: Keycode) -> bool {
        self.repeating
            .as_ref()
            .is_some_and(|(held, _)| *held == key)
    }
}
