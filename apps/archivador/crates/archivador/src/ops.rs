// SPDX-License-Identifier: GPL-3.0-or-later
//! What Archivador does to files. The long operations run on a thread of their own, under a bar
//! that says how far they are and can stop them, and what they did is remembered so it can be
//! taken back. Each one ends in an [`Outcome`], which the window applies.

use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use archivador_core::clipboard::{Clipboard, Mode};
use archivador_core::ops::Progress;
use archivador_core::undo::{Change, Stack};
use archivador_core::{archive, names, ops};
use egui::Context;

use crate::i18n::{fmt, items, tr};
use crate::system;

/// An operation that is over sooner than this shows nothing: a bar that only blinks is noise.
pub const WORTH_SHOWING: Duration = Duration::from_millis(400);

/// What an operation left behind.
#[derive(Debug, Default)]
pub struct Outcome {
    /// What to take back with Ctrl+Z.
    pub change: Option<Change>,
    /// An undo or redo that was carried out: whether it redid, and what it did.
    pub reverted: Option<(bool, Change)>,
    /// These files, in this folder, are to be selected.
    pub show: Option<(PathBuf, Vec<PathBuf>)>,
    pub toast: Option<String>,
    /// What the trash would not take, to delete for good if the person says so.
    pub refused: Vec<(PathBuf, String)>,
}

pub struct Job {
    pub title: String,
    pub progress: Arc<Progress>,
    pub started: Instant,
    done: mpsc::Receiver<Outcome>,
}

/// The operations running, and what was done, for Ctrl+Z.
#[derive(Default)]
pub struct Jobs {
    pub running: Vec<Job>,
    changes: Stack,
}

impl Jobs {
    pub fn start(
        &mut self,
        ctx: &Context,
        title: String,
        work: impl FnOnce(&Progress) -> Outcome + Send + 'static,
    ) {
        let progress = Arc::new(Progress::default());
        let theirs = progress.clone();
        let (send, done) = mpsc::channel();
        let ctx = ctx.clone();
        ctx.request_repaint_after(WORTH_SHOWING);
        std::thread::spawn(move || {
            let outcome = work(&theirs);
            if send.send(outcome).is_ok() {
                ctx.request_repaint();
            }
        });
        self.running.push(Job {
            title,
            progress,
            started: Instant::now(),
            done,
        });
    }

    /// The outcomes of the operations that ended, with what they did remembered.
    pub fn finished(&mut self) -> Vec<Outcome> {
        let mut ended = Vec::new();
        self.running.retain(|job| match job.done.try_recv() {
            Ok(outcome) => {
                ended.push(outcome);
                false
            }
            // A thread that died leaves no answer: its bar goes all the same.
            Err(mpsc::TryRecvError::Disconnected) => false,
            Err(mpsc::TryRecvError::Empty) => true,
        });
        for outcome in &mut ended {
            if let Some(change) = outcome.change.take() {
                self.record(change);
            }
            if let Some((redo, done)) = outcome.reverted.take() {
                self.changes.reverted(redo, done);
            }
        }
        ended
    }

    pub fn record(&mut self, change: Change) {
        self.changes.record(change);
    }

    pub fn can_undo(&self) -> bool {
        self.changes.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.changes.can_redo()
    }

    /// Undoes the last thing done to files, or does it again (`redo`).
    pub fn undo(&mut self, ctx: &Context, redo: bool) {
        let Some(change) = self.changes.take(redo) else {
            return;
        };
        let date = now();
        let title = tr(if redo { "Redoing…" } else { "Undoing…" }).to_owned();
        self.start(ctx, title, move |progress| {
            let (done, failed) = change.revert(&system::trash(), &date, progress);
            let toast = failed
                .first()
                .map(|(path, error)| format!("{}: {error}", name_of(path)));
            // What is where now, to show it.
            let there: Vec<PathBuf> = match &done {
                Change::Made(files) => files.clone(),
                Change::Moved(files) => files.iter().map(|(_, to)| to.clone()).collect(),
                Change::Trashed(_) => Vec::new(),
            };
            Outcome {
                show: there
                    .first()
                    .and_then(|p| p.parent())
                    .map(|dir| (dir.to_path_buf(), there.clone())),
                reverted: Some((redo, done)),
                toast,
                ..Outcome::default()
            }
        });
    }

    /// Puts the files of `clipboard` in `dir`.
    pub fn transfer(&mut self, ctx: &Context, clipboard: Clipboard, dir: PathBuf) {
        let mode = clipboard.mode;
        let text = match mode {
            Mode::Copy => "Copying {}…",
            Mode::Cut => "Moving {}…",
        };
        let title = job_title(text, &clipboard.paths);
        self.start(ctx, title, move |progress| {
            let outcome = clipboard.paste_with(&dir, progress);
            let change = match mode {
                Mode::Copy => {
                    Change::Made(outcome.pasted.iter().map(|(_, to)| to.clone()).collect())
                }
                Mode::Cut => Change::Moved(
                    outcome
                        .pasted
                        .iter()
                        .filter(|(from, to)| from != to)
                        .cloned()
                        .collect(),
                ),
            };
            let toast = outcome
                .failed
                .filter(|_| !progress.is_cancelled())
                .map(|(path, error)| format!("{}: {error}", name_of(&path)));
            let pasted = outcome.pasted.into_iter().map(|(_, to)| to).collect();
            Outcome {
                change: Some(change),
                show: Some((dir, pasted)),
                toast,
                ..Outcome::default()
            }
        });
    }

    /// Copies `paths` next to themselves.
    pub fn duplicate(&mut self, ctx: &Context, dir: PathBuf, paths: Vec<PathBuf>) {
        let word = tr("copy");
        self.start(ctx, job_title("Copying {}…", &paths), move |progress| {
            for path in &paths {
                progress.expect(ops::tree_size(path).0);
            }
            let mut made = Vec::new();
            let mut toast = None;
            for path in &paths {
                let target = names::copy_path(
                    path.parent().unwrap_or(Path::new("/")),
                    &name_of(path),
                    word,
                );
                if let Err(error) = ops::copy_with(path, &target, progress) {
                    if !progress.is_cancelled() {
                        toast = Some(format!("{}: {error}", name_of(path)));
                    }
                    break;
                }
                made.push(target);
            }
            Outcome {
                change: Some(Change::Made(made.clone())),
                show: Some((dir, made)),
                toast,
                ..Outcome::default()
            }
        });
    }

    pub fn move_to_trash(&mut self, ctx: &Context, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let date = now();
        let title = job_title("Moving {} to the trash…", &paths);
        self.start(ctx, title, move |progress| {
            let bin = system::trash();
            let mut moved = Vec::new();
            let mut refused = Vec::new();
            for path in paths {
                if progress.is_cancelled() {
                    break;
                }
                match bin.trash(&path, &date) {
                    Ok(name) => moved.push((path, name)),
                    Err(error) => refused.push((path, error.to_string())),
                }
            }
            let count = moved.len();
            Outcome {
                change: Some(Change::Trashed(moved)),
                toast: (count > 0).then(|| fmt("Moved {} to the trash", &items(count))),
                refused,
                ..Outcome::default()
            }
        });
    }

    /// Deletes for good: a big folder takes a while. `in_trash`: they are in the trash.
    pub fn delete(&mut self, ctx: &Context, paths: Vec<PathBuf>, in_trash: bool) {
        self.start(ctx, job_title("Deleting {}…", &paths), move |progress| {
            let bin = system::trash();
            let mut count = 0;
            for path in &paths {
                if progress.is_cancelled() {
                    break;
                }
                let done = if in_trash {
                    bin.delete(&name_of(path))
                } else {
                    ops::delete(path)
                };
                if let Err(error) = done {
                    return Outcome {
                        toast: Some(error.to_string()),
                        ..Outcome::default()
                    };
                }
                count += 1;
            }
            Outcome {
                toast: Some(fmt("Deleted {}", &items(count))),
                ..Outcome::default()
            }
        });
    }

    /// Puts back what is in the trash: each as its name there and the name it had.
    pub fn restore(&mut self, ctx: &Context, stored: Vec<(String, String)>) {
        self.start(ctx, tr("Restoring…").to_owned(), move |progress| {
            let bin = system::trash();
            let mut restored = Vec::new();
            let mut failed = None;
            for (stored, name) in stored {
                if progress.is_cancelled() {
                    break;
                }
                match bin.restore(&stored) {
                    Ok(path) => restored.push(path),
                    Err(error) => failed = Some(format!("{name}: {error}")),
                }
            }
            let count = restored.len();
            Outcome {
                change: Some(Change::Made(restored)),
                toast: failed.or_else(|| Some(fmt("Restored {}", &items(count)))),
                ..Outcome::default()
            }
        });
    }

    pub fn empty_trash(&mut self, ctx: &Context) {
        self.start(ctx, tr("Emptying the trash…").to_owned(), |_| Outcome {
            toast: system::trash().empty().err().map(|e| e.to_string()),
            ..Outcome::default()
        });
    }

    /// Packs `paths` into an archive called `name` in `dir`.
    pub fn compress(&mut self, ctx: &Context, dir: PathBuf, paths: Vec<PathBuf>, name: String) {
        let title = fmt("Compressing into “{}”…", &name);
        self.start(ctx, title, move |progress| {
            match archive::compress(&dir, &paths, &name, progress) {
                Ok(made) => Outcome {
                    change: Some(Change::Made(vec![made.clone()])),
                    show: Some((dir, vec![made])),
                    ..Outcome::default()
                },
                Err(error) => Outcome {
                    toast: (!progress.is_cancelled()).then(|| error.to_string()),
                    ..Outcome::default()
                },
            }
        });
    }

    /// Extracts archives, each next to itself.
    pub fn extract(&mut self, ctx: &Context, dir: PathBuf, paths: Vec<PathBuf>) {
        self.start(ctx, job_title("Extracting {}…", &paths), move |progress| {
            let mut made = Vec::new();
            let mut toast = None;
            for path in &paths {
                match archive::extract(path, progress) {
                    Ok(out) => made.push(out),
                    Err(error) => {
                        if !progress.is_cancelled() {
                            toast = Some(format!("{}: {error}", name_of(path)));
                        }
                        break;
                    }
                }
            }
            Outcome {
                change: Some(Change::Made(made.clone())),
                show: Some((dir, made)),
                toast,
                ..Outcome::default()
            }
        });
    }
}

/// Now, as the trash writes the time a file was deleted.
pub fn now() -> String {
    glib::DateTime::now_local()
        .ok()
        .and_then(|d| d.format("%Y-%m-%dT%H:%M:%S").ok())
        .map(|s| s.to_string())
        .unwrap_or_default()
}

pub fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// What an operation is called: what is being done, to one file or to how many.
fn job_title(text: &'static str, paths: &[PathBuf]) -> String {
    let what = match paths {
        [one] => format!("“{}”", name_of(one)),
        many => items(many.len()),
    };
    fmt(text, &what)
}

/// The archive name proposed for these: the only one's without its extension.
pub fn archive_name(dir: &Path, selected: &[archivador_core::entry::Entry]) -> String {
    let proposal = match selected {
        [one] if one.is_dir => format!("{}.zip", one.name),
        [one] => format!(
            "{}.zip",
            one.name
                .rfind('.')
                .filter(|&i| i > 0)
                .map_or(one.name.as_str(), |i| &one.name[..i])
        ),
        _ => format!("{}.zip", tr("Archive")),
    };
    name_of(&names::unique_path(dir, &proposal))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pane::tests::Scratch;

    fn wait(jobs: &mut Jobs) -> Vec<Outcome> {
        let started = Instant::now();
        loop {
            let ended = jobs.finished();
            if !ended.is_empty() {
                return ended;
            }
            assert!(started.elapsed() < Duration::from_secs(5), "too long");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_copy_is_remembered_and_undone() {
        let scratch = Scratch::new("jobs");
        let file = scratch.file("a.txt", "a");
        let into = scratch.0.join("into");
        std::fs::create_dir_all(&into).expect("a folder");
        let ctx = Context::default();
        let mut jobs = Jobs::default();
        jobs.transfer(&ctx, Clipboard::new(Mode::Copy, vec![file]), into.clone());
        let ended = wait(&mut jobs);
        let copy = into.join("a.txt");
        assert!(copy.is_file());
        assert_eq!(ended[0].show, Some((into, vec![copy.clone()])));
        assert!(jobs.can_undo() && !jobs.can_redo());
    }

    #[test]
    fn an_archive_name_comes_from_the_only_file() {
        let scratch = Scratch::new("names");
        let file = scratch.file("photo.png", "");
        let entry = archivador_core::entry::Entry::at(file).expect("an entry");
        assert_eq!(archive_name(&scratch.0, &[entry]), "photo.zip");
    }
}
