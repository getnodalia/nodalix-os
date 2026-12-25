// SPDX-License-Identifier: GPL-3.0-or-later
//! What is selected in a list of files: by path, so that it survives the folder being read again,
//! with the row the keyboard is on and the one a Shift range starts from.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Default, Clone)]
pub struct Selection {
    chosen: HashSet<PathBuf>,
    /// Where the keyboard is.
    cursor: Option<PathBuf>,
    /// Where a range starts.
    anchor: Option<PathBuf>,
}

impl Selection {
    pub fn contains(&self, path: &Path) -> bool {
        self.chosen.contains(path)
    }

    pub fn len(&self) -> usize {
        self.chosen.len()
    }

    pub fn clear(&mut self) {
        self.chosen.clear();
        self.anchor = None;
    }

    /// Exactly these, the first of them under the keyboard.
    pub fn set(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        let mut paths = paths.into_iter().peekable();
        self.cursor = paths.peek().cloned();
        self.anchor = self.cursor.clone();
        self.chosen = paths.collect();
    }

    /// Only this one.
    pub fn only(&mut self, path: &Path) {
        self.set([path.to_path_buf()]);
    }

    /// Drops what is no longer listed.
    pub fn keep(&mut self, listed: &[&Path]) {
        let listed: HashSet<&Path> = listed.iter().copied().collect();
        self.chosen.retain(|p| listed.contains(p.as_path()));
        if self.cursor.as_deref().is_some_and(|p| !listed.contains(p)) {
            self.cursor = None;
        }
        if self.anchor.as_deref().is_some_and(|p| !listed.contains(p)) {
            self.anchor = None;
        }
    }

    pub fn all(&mut self, listed: &[&Path]) {
        self.chosen = listed.iter().map(|p| p.to_path_buf()).collect();
    }

    /// A click on the row `at` of `listed`: alone it selects the file, with Ctrl it adds or takes
    /// it away, with Shift it selects from the anchor to it. A chooser for one file never has two.
    pub fn click(&mut self, listed: &[&Path], at: usize, ctrl: bool, shift: bool, multiple: bool) {
        let Some(&path) = listed.get(at) else { return };
        if shift && multiple {
            let from = self
                .anchor
                .as_deref()
                .and_then(|a| listed.iter().position(|p| *p == a))
                .unwrap_or(at);
            let (low, high) = (from.min(at), from.max(at));
            if !ctrl {
                self.chosen.clear();
            }
            self.chosen
                .extend(listed[low..=high].iter().map(|p| p.to_path_buf()));
            if self.anchor.is_none() {
                self.anchor = Some(path.to_path_buf());
            }
        } else if ctrl && multiple {
            if !self.chosen.remove(path) {
                self.chosen.insert(path.to_path_buf());
            }
            self.anchor = Some(path.to_path_buf());
        } else {
            self.chosen.clear();
            self.chosen.insert(path.to_path_buf());
            self.anchor = Some(path.to_path_buf());
        }
        self.cursor = Some(path.to_path_buf());
    }

    /// The keyboard moving by `step` rows; with Shift the range grows with it. Returns the row
    /// it is on now.
    pub fn step(&mut self, listed: &[&Path], step: isize, shift: bool, multiple: bool) -> usize {
        if listed.is_empty() {
            return 0;
        }
        let at = self
            .cursor
            .as_deref()
            .and_then(|c| listed.iter().position(|p| *p == c));
        let next = match at {
            Some(at) => at.saturating_add_signed(step).min(listed.len() - 1),
            None if step < 0 => listed.len() - 1,
            None => 0,
        };
        self.click(listed, next, false, shift, multiple);
        next
    }

    /// Everything a box drawn over `inside` touches, added to `base` (what was selected before the
    /// box, kept when Ctrl or Shift is held).
    pub fn boxed(&mut self, base: &HashSet<PathBuf>, inside: impl IntoIterator<Item = PathBuf>) {
        self.chosen = base.clone();
        self.chosen.extend(inside);
    }

    pub fn chosen(&self) -> &HashSet<PathBuf> {
        &self.chosen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> Vec<PathBuf> {
        ["a", "b", "c", "d"].iter().map(PathBuf::from).collect()
    }

    fn names(selection: &Selection, listed: &[&Path]) -> Vec<String> {
        listed
            .iter()
            .filter(|p| selection.contains(p))
            .map(|p| p.display().to_string())
            .collect()
    }

    #[test]
    fn ctrl_toggles_and_shift_takes_the_range_from_the_anchor() {
        let owned = paths();
        let listed: Vec<&Path> = owned.iter().map(PathBuf::as_path).collect();
        let mut selection = Selection::default();
        selection.click(&listed, 1, false, false, true);
        selection.click(&listed, 3, false, true, true);
        assert_eq!(names(&selection, &listed), ["b", "c", "d"]);
        selection.click(&listed, 0, false, true, true);
        assert_eq!(
            names(&selection, &listed),
            ["a", "b"],
            "from the same anchor"
        );
        selection.click(&listed, 3, true, false, true);
        assert_eq!(names(&selection, &listed), ["a", "b", "d"]);
        selection.click(&listed, 0, true, false, true);
        assert_eq!(names(&selection, &listed), ["b", "d"]);
    }

    #[test]
    fn a_chooser_for_one_file_keeps_one() {
        let owned = paths();
        let listed: Vec<&Path> = owned.iter().map(PathBuf::as_path).collect();
        let mut selection = Selection::default();
        selection.click(&listed, 0, false, false, false);
        selection.click(&listed, 2, false, true, false);
        selection.click(&listed, 3, true, false, false);
        assert_eq!(names(&selection, &listed), ["d"]);
    }

    #[test]
    fn the_keyboard_steps_and_stops_at_the_ends() {
        let owned = paths();
        let listed: Vec<&Path> = owned.iter().map(PathBuf::as_path).collect();
        let mut selection = Selection::default();
        assert_eq!(selection.step(&listed, 1, false, true), 0);
        assert_eq!(selection.step(&listed, -1, false, true), 0);
        assert_eq!(selection.step(&listed, 2, true, true), 2);
        assert_eq!(names(&selection, &listed), ["a", "b", "c"]);
        assert_eq!(selection.step(&listed, 10, false, true), 3);
        assert_eq!(names(&selection, &listed), ["d"]);
    }

    #[test]
    fn what_is_gone_is_no_longer_selected() {
        let owned = paths();
        let listed: Vec<&Path> = owned.iter().map(PathBuf::as_path).collect();
        let mut selection = Selection::default();
        selection.all(&listed);
        selection.keep(&listed[..2]);
        assert_eq!(selection.len(), 2);
    }
}
