// SPDX-License-Identifier: GPL-3.0-or-later
//! Archivador uses the home trash. Neither enumerate it nor open any of its files.
use std::path::{Path, PathBuf};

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

pub fn full() -> bool {
    files(|name| std::env::var_os(name).map(PathBuf::from)).is_some_and(|p| occupied(&p))
}

#[cfg(test)]
mod tests {
    use super::*;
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
