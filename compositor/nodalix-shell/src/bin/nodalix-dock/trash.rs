// SPDX-License-Identifier: GPL-3.0-or-later
//! Archivador uses the home trash. Neither enumerate it nor open any of its files.
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    time::Duration,
};

fn files(var: impl Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    let dir = var("XDG_DATA_HOME")
        .filter(|p| p.is_absolute())
        .or_else(|| {
            var("HOME")
                .filter(|p| p.is_absolute())
                .map(|p| p.join(".local/share"))
        })?;
    Some(dir.join("Trash/files"))
}

fn occupied(dir: &Path) -> bool {
    dir.read_dir()
        .is_ok_and(|mut entries| matches!(entries.next(), Some(Ok(_))))
}

#[derive(Default)]
pub struct Monitor {
    control: Option<Sender<Option<u64>>>,
    generation: u64,
    full: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Update {
    generation: u64,
    full: bool,
}

impl Monitor {
    pub fn start(&mut self, visible: bool, publish: impl Fn(Update) -> bool + Send + 'static) {
        let (control, changes) = mpsc::channel();
        self.control = Some(control);
        self.set_visible(visible);
        std::thread::spawn(move || {
            let path = files(|name| std::env::var_os(name).map(PathBuf::from));
            // Reopen the path on every probe in case Archivador replaced it.
            run(
                changes,
                Duration::from_secs(2),
                || path.as_deref().is_some_and(occupied),
                publish,
            );
        });
    }

    pub fn set_visible(&mut self, visible: bool) {
        // Reject queued results even when a hide/show pair landed in one frame.
        self.generation = self.generation.wrapping_add(1);
        self.full = false;
        if let Some(control) = &self.control
            && control.send(visible.then_some(self.generation)).is_err()
        {
            self.control = None;
        }
    }

    pub fn apply(&mut self, update: Update) -> bool {
        if update.generation != self.generation || update.full == self.full {
            return false;
        }
        self.full = update.full;
        true
    }

    pub fn full(&self) -> bool {
        self.full
    }
}

fn run(
    changes: Receiver<Option<u64>>,
    interval: Duration,
    mut probe: impl FnMut() -> bool,
    mut publish: impl FnMut(Update) -> bool,
) {
    let mut active = None;
    let mut last = false;
    loop {
        let change = if let Some(generation) = active {
            let full = probe();
            if full != last && !publish(Update { generation, full }) {
                return;
            }
            last = full;
            match changes.recv_timeout(interval) {
                Ok(change) => change,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            // No timer, filesystem access or UI wakeups while disabled.
            let Ok(change) = changes.recv() else { return };
            change
        };
        active = changes.try_iter().last().unwrap_or(change);
        last = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_at_startup_or_after_a_burst_never_probes() {
        for commands in [vec![None], vec![Some(1), None, Some(3), None]] {
            let (send, receive) = mpsc::channel();
            for command in commands {
                send.send(command).unwrap();
            }
            drop(send);
            run(
                receive,
                Duration::ZERO,
                || panic!("hidden probe"),
                |_| panic!("unexpected update"),
            );
        }
    }

    #[test]
    fn only_occupancy_changes_wake_the_dock() {
        let (send, receive) = mpsc::channel();
        send.send(Some(1)).unwrap();
        let mut samples = [false, false, true, true, true, false].into_iter();
        let mut updates = Vec::new();
        run(
            receive,
            Duration::ZERO,
            || samples.next().unwrap(),
            |update| {
                updates.push(update);
                updates.len() < 2
            },
        );
        assert_eq!(samples.next(), None);
        assert_eq!(
            updates,
            [
                Update {
                    generation: 1,
                    full: true
                },
                Update {
                    generation: 1,
                    full: false
                },
            ]
        );
    }

    #[test]
    fn reopening_publishes_a_fresh_result_and_rejects_stale_events() {
        let (control, changes) = mpsc::channel();
        let mut monitor = Monitor {
            control: Some(control),
            ..Monitor::default()
        };
        monitor.set_visible(true);
        let mut probes = 0;
        run(
            changes,
            Duration::from_secs(10),
            || {
                probes += 1;
                true
            },
            |update| {
                let first = update.generation == 1;
                assert!(monitor.apply(update));
                assert!(monitor.full());
                if first {
                    monitor.set_visible(false);
                    assert!(!monitor.full());
                    monitor.set_visible(true);
                    assert!(!monitor.apply(Update {
                        generation: 1,
                        full: true
                    }));
                    assert!(!monitor.full());
                }
                first
            },
        );
        assert_eq!(probes, 2);
        assert!(monitor.full());
    }

    #[test]
    fn only_the_persons_trash_counts_including_hidden_files() {
        let home = std::env::temp_dir().join(format!("nodalix-bin-{}", std::process::id()));
        let path = files(|key| {
            Some(if key == "HOME" {
                home.clone()
            } else {
                "relative".into()
            })
        })
        .unwrap();
        assert_eq!(path, home.join(".local/share/Trash/files"));
        assert_eq!(
            files(|_| Some(home.clone())),
            Some(home.join("Trash/files"))
        );
        assert_eq!(files(|_| None), None);
        assert!(!occupied(&path));
        std::fs::create_dir_all(&path).unwrap();
        assert!(!occupied(&path));
        std::fs::write(path.join(".hidden"), b"x").unwrap();
        assert!(occupied(&path));
        std::fs::remove_file(path.join(".hidden")).unwrap();
        assert!(!occupied(&path));
        std::fs::remove_dir_all(home).unwrap();
    }
}
