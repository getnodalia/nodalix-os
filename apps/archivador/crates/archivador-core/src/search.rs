//! Looking for a name in a folder and everything under it.

use std::collections::VecDeque;
use std::path::Path;

use crate::entry::{self, Entry};
use crate::ops::Progress;

/// Folders that hold the system's view of itself rather than files: endless and not worth reading.
const NOT_FILES: &[&str] = &["/proc", "/sys", "/dev", "/run"];

/// What a search came up with.
#[derive(Debug, Default)]
pub struct Found {
    pub entries: Vec<Entry>,
    /// The search stopped at its limit: there may be more.
    pub more: bool,
}

/// The files and folders under `root` whose name contains `needle`, the closest to `root` first.
/// Links to folders are listed but not followed, so the walk always ends. Stops after `limit`
/// results, or as soon as `progress` is cancelled.
pub fn find(
    root: &Path,
    needle: &str,
    show_hidden: bool,
    limit: usize,
    progress: &Progress,
) -> Found {
    let mut found = Found::default();
    let needle = needle.to_lowercase();
    if needle.is_empty() {
        return found;
    }
    let mut pending = VecDeque::from([root.to_path_buf()]);
    while let Some(dir) = pending.pop_front() {
        if progress.is_cancelled() {
            break;
        }
        let Ok(mut entries) = entry::read_dir(&dir) else {
            continue;
        };
        entries.sort_by(|a, b| crate::names::natural_cmp(&a.name, &b.name));
        for entry in entries {
            if entry.is_hidden() && !show_hidden {
                continue;
            }
            if entry.is_dir
                && !entry.is_link
                && !NOT_FILES.iter().any(|p| entry.path == Path::new(p))
            {
                pending.push_back(entry.path.clone());
            }
            if entry.name.to_lowercase().contains(&needle) {
                if found.entries.len() == limit {
                    found.more = true;
                    return found;
                }
                found.entries.push(entry);
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn names_are_found_below_the_folder_closest_first() {
        let dir = std::env::temp_dir().join(format!("archivador-search-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("a/b")).unwrap();
        fs::create_dir_all(dir.join(".cache")).unwrap();
        fs::write(dir.join("a/b/Report.txt"), "").unwrap();
        fs::write(dir.join("a/report old.txt"), "").unwrap();
        fs::write(dir.join(".cache/report"), "").unwrap();
        // A link back up does not make the walk endless.
        std::os::unix::fs::symlink(&dir, dir.join("a/loop")).unwrap();
        let progress = Progress::default();
        let names = |found: &Found| -> Vec<String> {
            found.entries.iter().map(|e| e.name.clone()).collect()
        };
        let found = find(&dir, "report", false, 10, &progress);
        assert_eq!(names(&found), ["report old.txt", "Report.txt"]);
        assert!(!found.more);
        assert_eq!(find(&dir, "report", true, 10, &progress).entries.len(), 3);
        let first = find(&dir, "report", false, 1, &progress);
        assert!(first.more);
        assert_eq!(first.entries.len(), 1);
        assert!(find(&dir, "", false, 10, &progress).entries.is_empty());
        progress.cancel();
        assert!(find(&dir, "report", false, 10, &progress)
            .entries
            .is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }
}
