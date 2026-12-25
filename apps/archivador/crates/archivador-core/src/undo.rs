//! Taking back what was done to files. Nothing here deletes: what has to go goes to the trash, and
//! what has to come back never replaces a file that took its place.

use std::io;
use std::path::PathBuf;

use crate::ops;
use crate::trash::Trash;

/// Something that was done and can be taken back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// Files and folders that did not exist before: new ones, copies, restored ones.
    Made(Vec<PathBuf>),
    /// Files that went to the trash: where each was, and its name in the trash.
    Trashed(Vec<(PathBuf, String)>),
    /// Files that were moved or renamed, as (from, to).
    Moved(Vec<(PathBuf, PathBuf)>),
}

impl Change {
    pub fn is_empty(&self) -> bool {
        match self {
            Change::Made(files) => files.is_empty(),
            Change::Trashed(files) => files.is_empty(),
            Change::Moved(files) => files.is_empty(),
        }
    }

    /// Takes the change back. Returns what that did, which is what redoes it, and what could not
    /// be done. `date` is the deletion time of what goes to the trash (see [`Trash::trash`]).
    pub fn revert(
        &self,
        trash: &Trash,
        date: &str,
        progress: &ops::Progress,
    ) -> (Change, Vec<(PathBuf, io::Error)>) {
        let mut failed = Vec::new();
        let done = match self {
            Change::Made(files) => Change::Trashed(
                files
                    .iter()
                    .filter_map(|path| match trash.trash(path, date) {
                        Ok(name) => Some((path.clone(), name)),
                        Err(error) => {
                            failed.push((path.clone(), error));
                            None
                        }
                    })
                    .collect(),
            ),
            Change::Trashed(files) => Change::Made(
                files
                    .iter()
                    .filter_map(|(was, name)| match trash.restore(name) {
                        Ok(path) => Some(path),
                        Err(error) => {
                            failed.push((was.clone(), error));
                            None
                        }
                    })
                    .collect(),
            ),
            Change::Moved(files) => Change::Moved(
                files
                    .iter()
                    .rev()
                    .filter_map(|(from, to)| {
                        let back = from
                            .parent()
                            .map_or(Ok(()), std::fs::create_dir_all)
                            .and_then(|()| ops::move_with(to, from, progress));
                        match back {
                            Ok(()) => Some((to.clone(), from.clone())),
                            Err(error) => {
                                failed.push((to.clone(), error));
                                None
                            }
                        }
                    })
                    .collect(),
            ),
        };
        (done, failed)
    }
}

/// How many changes can be taken back.
const KEPT: usize = 50;

/// The changes made in this session, newest last.
#[derive(Debug, Default)]
pub struct Stack {
    undo: Vec<Change>,
    redo: Vec<Change>,
}

impl Stack {
    /// Remembers a change the user just made. What was undone before can no longer be redone.
    pub fn record(&mut self, change: Change) {
        if change.is_empty() {
            return;
        }
        self.redo.clear();
        self.undo.push(change);
        if self.undo.len() > KEPT {
            self.undo.remove(0);
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// The change to revert to undo (`redo` false) or to redo.
    pub fn take(&mut self, redo: bool) -> Option<Change> {
        if redo {
            self.redo.pop()
        } else {
            self.undo.pop()
        }
    }

    /// Puts back what [`Change::revert`] did, so it can go the other way.
    pub fn reverted(&mut self, redo: bool, done: Change) {
        if done.is_empty() {
            return;
        }
        if redo {
            self.undo.push(done);
        } else {
            self.redo.push(done);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("archivador-undo-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Undoes the last change, checks, and redoes it.
    fn round(stack: &mut Stack, trash: &Trash, redo: bool) {
        let change = stack.take(redo).unwrap();
        let (done, failed) = change.revert(trash, "2026-01-01T00:00:00", &Default::default());
        assert!(failed.is_empty(), "{failed:?}");
        stack.reverted(redo, done);
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    #[test]
    fn a_new_file_goes_to_the_trash_and_comes_back() {
        let dir = temp("made");
        let trash = Trash::new(&dir.join("data"));
        fs::write(dir.join("new"), "text").unwrap();
        let mut stack = Stack::default();
        stack.record(Change::Made(vec![dir.join("new")]));
        round(&mut stack, &trash, false);
        assert!(!dir.join("new").exists());
        assert!(!stack.can_undo() && stack.can_redo());
        round(&mut stack, &trash, true);
        assert_eq!(read(&dir.join("new")), "text");
        round(&mut stack, &trash, false);
        assert!(!dir.join("new").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_move_goes_back_without_replacing_anything() {
        let dir = temp("moved");
        let trash = Trash::new(&dir.join("data"));
        fs::write(dir.join("b"), "moved").unwrap();
        let change = Change::Moved(vec![(dir.join("a"), dir.join("b"))]);
        // Something took the old name meanwhile: it stays, and so does the moved file.
        fs::write(dir.join("a"), "newer").unwrap();
        let (done, failed) = change.revert(&trash, "", &Default::default());
        assert!(done.is_empty());
        assert_eq!(failed.len(), 1);
        assert_eq!(read(&dir.join("a")), "newer");
        assert_eq!(read(&dir.join("b")), "moved");
        fs::remove_file(dir.join("a")).unwrap();
        let (done, failed) = change.revert(&trash, "", &Default::default());
        assert!(failed.is_empty());
        assert_eq!(done, Change::Moved(vec![(dir.join("b"), dir.join("a"))]));
        assert_eq!(read(&dir.join("a")), "moved");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_new_change_forgets_what_was_undone() {
        let mut stack = Stack::default();
        stack.record(Change::Made(Vec::new()));
        assert!(!stack.can_undo());
        stack.record(Change::Made(vec!["/a".into()]));
        stack.reverted(false, Change::Trashed(vec![("/z".into(), "z".into())]));
        assert!(stack.can_redo());
        stack.record(Change::Made(vec!["/b".into()]));
        assert!(!stack.can_redo());
    }
}
