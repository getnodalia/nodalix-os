//! The files the arrow keys move through.

use std::path::{Path, PathBuf};

use archivador_core::entry::{compare, read_dir, SortKey};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playlist {
    items: Vec<PathBuf>,
    at: usize,
}

impl Playlist {
    /// What to show for the paths a start named. One file previews with its neighbours in the
    /// folder (flip through a folder of photos), several preview just themselves. `None` when
    /// there is nothing to show.
    pub fn for_paths(paths: &[PathBuf]) -> Option<Self> {
        match paths {
            [] => None,
            [one] => Some(Self::with_neighbours(one)),
            many => Some(Self {
                items: many.to_vec(),
                at: 0,
            }),
        }
    }

    fn with_neighbours(path: &Path) -> Self {
        let alone = Self {
            items: vec![path.to_path_buf()],
            at: 0,
        };
        if path.is_dir() {
            return alone;
        }
        let Some(dir) = path.parent() else {
            return alone;
        };
        let Ok(mut entries) = read_dir(dir) else {
            return alone;
        };
        entries.retain(|e| !e.is_dir && !e.is_hidden());
        entries.sort_by(|a, b| compare(a, b, SortKey::Name, false));
        let items: Vec<PathBuf> = entries.into_iter().map(|e| e.path).collect();
        match items.iter().position(|p| p == path) {
            Some(at) => Self { items, at },
            // A hidden file, or one that was just removed: just itself.
            None => alone,
        }
    }

    pub fn current(&self) -> &Path {
        &self.items[self.at]
    }

    pub fn position(&self) -> (usize, usize) {
        (self.at + 1, self.items.len())
    }

    /// The path `by` steps away, without moving.
    pub fn peek(&self, by: isize) -> Option<&Path> {
        let at = self.at.checked_add_signed(by)?;
        self.items.get(at).map(PathBuf::as_path)
    }

    /// Moves to the next file `wanted` says yes to, going round to the start after the last.
    /// Whether it moved.
    pub fn advance(&mut self, wanted: impl Fn(&Path) -> bool) -> bool {
        let len = self.items.len();
        let next = (1..len)
            .map(|by| (self.at + by) % len)
            .find(|&at| wanted(&self.items[at]));
        match next {
            Some(at) => {
                self.at = at;
                true
            }
            None => false,
        }
    }

    /// Moves `by` steps; stops at the ends. Whether it moved.
    pub fn step(&mut self, by: isize) -> bool {
        match self
            .at
            .checked_add_signed(by)
            .filter(|&i| i < self.items.len())
        {
            Some(at) => {
                self.at = at;
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(files: &[&str]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "vista-playlist-{}-{}",
            std::process::id(),
            files.len()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        for f in files {
            std::fs::write(dir.join(f), "x").unwrap();
        }
        dir
    }

    #[test]
    fn nothing_to_show() {
        assert_eq!(Playlist::for_paths(&[]), None);
    }

    #[test]
    fn one_file_brings_its_neighbours() {
        let dir = folder(&["b.png", "a.png", "c2.png", "c10.png", ".hidden"]);
        let mut p = Playlist::for_paths(&[dir.join("b.png")]).unwrap();
        // Natural order, no hidden files, no folders.
        assert_eq!(p.position(), (2, 4));
        assert!(p.step(1));
        assert_eq!(p.current(), dir.join("c2.png"));
        assert!(p.step(1));
        assert_eq!(p.current(), dir.join("c10.png"));
        assert!(!p.step(1));
        assert!(p.step(-3));
        assert_eq!(p.current(), dir.join("a.png"));
        assert!(!p.step(-1));
        assert_eq!(p.peek(1), Some(dir.join("b.png").as_path()));
        assert_eq!(p.peek(-1), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn advancing_skips_what_is_not_wanted_and_goes_round() {
        let files: Vec<PathBuf> = ["a.png", "b.txt", "c.png", "d.txt"]
            .iter()
            .map(|n| Path::new("/x").join(n))
            .collect();
        let mut p = Playlist::for_paths(&files).unwrap();
        let png = |path: &Path| path.extension().is_some_and(|e| e == "png");
        assert!(p.advance(png));
        assert_eq!(p.current(), files[2]);
        assert!(p.advance(png));
        assert_eq!(p.current(), files[0]);
        // Nothing else to go to: it stays.
        assert!(!p.advance(|path| path == files[0]));
        assert!(!p.advance(|_| false));
        assert_eq!(p.current(), files[0]);
    }

    #[test]
    fn several_files_are_just_those() {
        let a = PathBuf::from("/x/a");
        let b = PathBuf::from("/y/b");
        let p = Playlist::for_paths(&[a.clone(), b]).unwrap();
        assert_eq!(p.position(), (1, 2));
        assert_eq!(p.current(), a);
    }

    #[test]
    fn a_missing_or_hidden_file_is_alone() {
        let p = Playlist::for_paths(&[PathBuf::from("/no/such/file")]).unwrap();
        assert_eq!(p.position(), (1, 1));
        let dir = folder(&[".only"]);
        let p = Playlist::for_paths(&[dir.join(".only")]).unwrap();
        assert_eq!(p.position(), (1, 1));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
