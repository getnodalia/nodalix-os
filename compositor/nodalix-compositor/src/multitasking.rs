// SPDX-License-Identifier: GPL-3.0-or-later
//! Live desktop preferences. GSettings runs on its own sleeping GLib context.
//! Input and drawing use only a copy of the current values.

use std::{cell::Cell, process::Command, rc::Rc, sync::mpsc, thread, time::Duration};

use gio::{Settings, SettingsSchemaSource, glib, prelude::*};
use smithay::reexports::calloop::channel;

use crate::State;

const SCHEMA: &str = "os.nodalix.multitasking";
const TILING: &str = "auto-tiling";
pub const DEFAULT_HOLD: Duration = Duration::from_millis(420);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preferences {
    auto_tiling: bool,
    pub overflow_workspace: bool,
    pub edge_transfer: bool,
    pub edge_delay: Duration,
    pub workspace_gestures: bool,
    pub reverse_swipe: bool,
    pub current_workspace_only: bool,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            auto_tiling: false,
            overflow_workspace: true,
            edge_transfer: true,
            edge_delay: DEFAULT_HOLD,
            workspace_gestures: true,
            reverse_swipe: false,
            current_workspace_only: false,
        }
    }
}

fn legacy() -> bool {
    Command::new("dconf")
        .args(["read", "/com/nodalix/shell/extensions/autotiling/enabled"])
        .output()
        .is_ok_and(|answer| answer.status.success() && answer.stdout.starts_with(b"true"))
}

fn settings() -> Option<Settings> {
    let schema = SettingsSchemaSource::default()?.lookup(SCHEMA, true)?;
    if schema.path()?.as_str() != "/os/nodalix/multitasking/" {
        return None;
    }
    // During a partial upgrade GLib would abort on a missing key.
    for key in [
        TILING,
        "overflow-workspace",
        "edge-transfer",
        "workspace-gestures",
        "reverse-swipe",
        "current-workspace-only",
        "edge-delay",
    ] {
        let kind = if key == "edge-delay" { "i" } else { "b" };
        if !schema.has_key(key) || schema.key(key).value_type().as_str() != kind {
            return None;
        }
    }
    Some(Settings::new_full(
        &schema,
        gio::SettingsBackend::NONE,
        None,
    ))
}

fn read(s: &Settings) -> Preferences {
    Preferences {
        auto_tiling: s.boolean(TILING),
        overflow_workspace: s.boolean("overflow-workspace"),
        edge_transfer: s.boolean("edge-transfer"),
        edge_delay: Duration::from_millis(s.int("edge-delay").clamp(260, 650) as u64),
        workspace_gestures: s.boolean("workspace-gestures"),
        reverse_swipe: s.boolean("reverse-swipe"),
        current_workspace_only: s.boolean("current-workspace-only"),
    }
}

#[derive(Default)]
pub struct Controller {
    pub prefs: Preferences,
    writes: Option<async_channel::Sender<(u64, bool)>>,
    serial: u64,
    pending: Option<(u64, Preferences)>,
}

impl Controller {
    /// Each shortcut is visible immediately. Coalesce pending writes to the
    /// last choice, including when a previous write is still being delivered.
    pub fn save(&mut self, enabled: bool) {
        self.serial = self.serial.wrapping_add(1);
        self.prefs.auto_tiling = enabled;
        if let Some(tx) = &self.writes
            && tx.force_send((self.serial, enabled)).is_err()
        {
            tracing::warn!("multitasking preferences unavailable");
            self.writes = None;
        }
    }

    fn take_changes(&mut self) -> Option<bool> {
        let (serial, mut next) = self.pending.take()?;
        // Never replay an older panel click over a newer shortcut. An
        // unrelated preference must not undo the session's startup override.
        if serial != self.serial {
            next.auto_tiling = self.prefs.auto_tiling;
        }
        let changed = self.prefs.auto_tiling != next.auto_tiling;
        self.prefs = next;
        changed.then_some(next.auto_tiling)
    }
}

impl State {
    pub fn refresh_multitasking(&mut self) {
        if self.multitasking.pending.is_none()
            || self.carried.is_some()
            || self.lock.locked
            || self.setup_active()
        {
            return;
        }
        if let Some(on) = self.multitasking.take_changes() {
            self.apply_mosaic(on);
        }
    }
}

fn subscribe(s: &Settings, updates: channel::Sender<(u64, Preferences)>) -> Rc<Cell<u64>> {
    let serial = Rc::new(Cell::new(0));
    let seen = serial.clone();
    s.connect_changed(None, move |settings, _| {
        let _ = updates.send((seen.get(), read(settings)));
    });
    serial
}

async fn watch(
    ready: mpsc::SyncSender<Preferences>,
    updates: channel::Sender<(u64, Preferences)>,
    writes: async_channel::Receiver<(u64, bool)>,
) {
    let Some(s) = settings() else {
        return;
    };
    // Preserve an existing opt-in when moving from the old extension. Never
    // write to the legacy key, or overwrite an explicit native opt-out.
    if s.user_value(TILING).is_none() && legacy() && s.set_boolean(TILING, true).is_err() {
        tracing::warn!("could not import the previous automatic tiling preference");
    }
    let serial = subscribe(&s, updates);
    // Read after subscribing. GSettings starts observing keys on first read.
    if ready.send(read(&s)).is_err() {
        return;
    }
    while let Ok((id, enabled)) = writes.recv().await {
        serial.set(id);
        if let Err(error) = s.set_boolean(TILING, enabled) {
            tracing::warn!(%error, "automatic tiling changed for this session only");
        }
    }
    Settings::sync();
}

fn start(state: &mut State) -> Option<Preferences> {
    let (tx, rx) = async_channel::bounded(1);
    let (ready, initial) = mpsc::sync_channel(1);
    let (updates, events) = channel::channel();
    state
        .loop_handle
        .insert_source(events, |event, (), state| {
            if let channel::Event::Msg(snapshot) = event {
                state.multitasking.pending = Some(snapshot);
            }
        })
        .ok()?;
    thread::Builder::new()
        .name("multitasking".into())
        .spawn(move || {
            let context = glib::MainContext::new();
            context.block_on(watch(ready, updates, rx));
        })
        .ok()?;
    let prefs = initial.recv().ok()?;
    state.multitasking.writes = Some(tx);
    Some(prefs)
}

pub fn init(state: &mut State, native: bool) {
    // A nested test window must never modify the enclosing desktop.
    let prefs = if native {
        start(state)
    } else {
        settings().as_ref().map(read)
    }
    .unwrap_or_else(|| Preferences {
        auto_tiling: legacy(),
        ..Preferences::default()
    });
    state.multitasking.prefs = prefs;
    state.mosaic.on = std::env::var("NODALIX_TILING").map_or(prefs.auto_tiling, |s| s == "1");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_settings_and_compositor_share_live_changes_without_a_session_bus() {
        let directory = glib::mkdtemp(std::env::temp_dir().join("nodalix-prefs-XXXXXX")).unwrap();
        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../data");
        let compiled = Command::new("glib-compile-schemas")
            .args(["--strict", "--schema-file"])
            .arg(data.join("os.nodalix.dock.gschema.xml"))
            .arg("--targetdir")
            .arg(&directory)
            .status()
            .unwrap();
        assert!(compiled.success());
        let source = SettingsSchemaSource::from_directory(&directory, None, false).unwrap();
        let schema = source.lookup(SCHEMA, false).unwrap();
        let backend = gio::memory_settings_backend_new();
        glib::MainContext::new()
            .with_thread_default(|| {
                let engine = Settings::new_full(&schema, Some(&backend), None);
                let page = Settings::new_full(&schema, Some(&backend), None);
                let (updates, events) = channel::channel();
                let serial = subscribe(&engine, updates);
                assert_eq!(read(&engine), Preferences::default());
                page.set_int("edge-delay", 650).unwrap();
                let (id, changed) = events.try_recv().unwrap();
                assert_eq!(id, 0);
                assert_eq!(changed.edge_delay, Duration::from_millis(650));
                serial.set(7);
                engine.set_boolean(TILING, true).unwrap();
                assert!(page.boolean(TILING));
                assert_eq!(events.try_recv().unwrap(), (7, read(&page)));
                page.reset(TILING);
                assert!(!events.try_recv().unwrap().1.auto_tiling);
            })
            .unwrap();
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn rapid_shortcuts_coalesce_and_stale_echoes_keep_unrelated_edits() {
        let (tx, rx) = async_channel::bounded(1);
        let mut controller = Controller {
            writes: Some(tx),
            ..Default::default()
        };
        controller.save(true);
        controller.save(false);
        assert_eq!(rx.try_recv(), Ok((2, false)));
        assert!(rx.is_empty());
        controller.pending = Some((
            1,
            Preferences {
                auto_tiling: true,
                edge_transfer: false,
                ..Default::default()
            },
        ));
        assert_eq!(controller.take_changes(), None);
        assert!(!controller.prefs.auto_tiling);
        assert!(!controller.prefs.edge_transfer);
        controller.pending = Some((
            2,
            Preferences {
                auto_tiling: true,
                ..controller.prefs
            },
        ));
        assert_eq!(controller.take_changes(), Some(true));
    }

    #[test]
    fn other_edits_do_not_override_the_session_or_repeat_a_toggle() {
        let mut controller = Controller::default();
        let change = (
            0,
            Preferences {
                reverse_swipe: true,
                ..Preferences::default()
            },
        );
        controller.pending = Some(change);
        assert_eq!(controller.take_changes(), None);
        assert!(controller.prefs.reverse_swipe);
        controller.save(true);
        controller.pending = Some((1, controller.prefs));
        assert_eq!(controller.take_changes(), None);
        assert_eq!(controller.take_changes(), None);
    }
}
