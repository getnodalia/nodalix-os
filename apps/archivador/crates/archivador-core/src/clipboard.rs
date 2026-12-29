//! Copy, cut and paste inside Archivador.

use std::io;
use std::path::{Path, PathBuf};

use crate::names::unique_path;
use crate::ops;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Copy,
    Cut,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clipboard {
    pub mode: Mode,
    pub paths: Vec<PathBuf>,
}

/// The full paths of `paths` as text, one per line and without a final newline, ready to paste
/// into a terminal, an editor or a dialog. This is what "Copy location" puts on the clipboard.
pub fn locations_text(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|path| path.to_string_lossy())
        .collect::<Vec<_>>()
        .join("\n")
}

impl Clipboard {
    pub fn new(mode: Mode, paths: Vec<PathBuf>) -> Self {
        Self { mode, paths }
    }

    /// Puts the files in `dir`. A copy keeps both; a cut moves, and moving a file into the folder
    /// it is already in changes nothing. A name that is taken becomes `name (2)`. Returns where
    /// each pasted file ended up, or the first thing that went wrong.
    pub fn paste(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        let mut outcome = self.paste_with(dir, &ops::Progress::default());
        match outcome.failed.take() {
            Some((_, error)) => Err(error),
            None => Ok(outcome.pasted.into_iter().map(|(_, to)| to).collect()),
        }
    }

    /// [`Clipboard::paste`], telling `progress` how far it is. It stops at the first error or at
    /// a cancel, and says what had been done by then, so that it can be taken back.
    pub fn paste_with(&self, dir: &Path, progress: &ops::Progress) -> Outcome {
        let mut outcome = Outcome::default();
        // A cut on the same drive is a rename, with nothing to measure.
        if self.mode == Mode::Copy {
            for source in &self.paths {
                progress.expect(ops::tree_size(source).0);
            }
        }
        for source in &self.paths {
            if progress.is_cancelled() {
                break;
            }
            let Some(name) = source.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if self.mode == Mode::Cut && source.parent() == Some(dir) {
                outcome.pasted.push((source.clone(), source.clone()));
                continue;
            }
            let target = unique_path(dir, name);
            let done = match self.mode {
                Mode::Copy => ops::copy_with(source, &target, progress),
                Mode::Cut => ops::move_with(source, &target, progress),
            };
            match done {
                Ok(()) => outcome.pasted.push((source.clone(), target)),
                Err(_) if progress.is_cancelled() => break,
                Err(error) => {
                    outcome.failed = Some((source.clone(), error));
                    break;
                }
            }
        }
        outcome
    }
}

/// How a paste went.
#[derive(Debug, Default)]
pub struct Outcome {
    /// Where each file was and where it is now.
    pub pasted: Vec<(PathBuf, PathBuf)>,
    pub failed: Option<(PathBuf, io::Error)>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn locations_are_full_paths_one_per_line() {
        assert_eq!(locations_text(&[]), "");
        assert_eq!(
            locations_text(&[PathBuf::from("/home/ana/My file.txt")]),
            "/home/ana/My file.txt"
        );
        assert_eq!(
            locations_text(&[PathBuf::from("/home/ana/a"), PathBuf::from("/tmp/b c")]),
            "/home/ana/a\n/tmp/b c"
        );
    }

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("archivador-clip-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("one")).unwrap();
        fs::create_dir_all(dir.join("two")).unwrap();
        dir
    }

    #[test]
    fn copying_twice_into_one_folder_keeps_every_copy() {
        let dir = temp("copy");
        fs::write(dir.join("one/a.txt"), "A").unwrap();
        let clip = Clipboard::new(Mode::Copy, vec![dir.join("one/a.txt")]);
        let first = clip.paste(&dir.join("two")).unwrap();
        let second = clip.paste(&dir.join("two")).unwrap();
        assert_eq!(first, [dir.join("two/a.txt")]);
        assert_eq!(second, [dir.join("two/a (2).txt")]);
        assert!(dir.join("one/a.txt").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cutting_moves_and_cutting_into_the_same_folder_is_a_no_op() {
        let dir = temp("cut");
        fs::write(dir.join("one/a.txt"), "A").unwrap();
        let clip = Clipboard::new(Mode::Cut, vec![dir.join("one/a.txt")]);
        assert_eq!(
            clip.paste(&dir.join("one")).unwrap(),
            [dir.join("one/a.txt")]
        );
        assert!(dir.join("one/a.txt").exists());
        assert_eq!(
            clip.paste(&dir.join("two")).unwrap(),
            [dir.join("two/a.txt")]
        );
        assert!(!dir.join("one/a.txt").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_missing_source_is_an_error_and_stops_the_paste() {
        let dir = temp("missing");
        fs::write(dir.join("one/b.txt"), "B").unwrap();
        let clip = Clipboard::new(
            Mode::Copy,
            vec![dir.join("one/gone.txt"), dir.join("one/b.txt")],
        );
        assert!(clip.paste(&dir.join("two")).is_err());
        assert!(!dir.join("two/b.txt").exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}
