//! Replacing a file without risking it: what is written goes beside it first.

use std::fs;
use std::path::{Path, PathBuf};

/// Where a file is written before it replaces `dest`: next to it, so that the rename stays on
/// one file system and is atomic.
pub fn temp_for(dest: &Path) -> PathBuf {
    let name = dest.file_name().map_or_else(
        || "document".to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    dest.with_file_name(format!(".{name}.vista-{}.tmp", std::process::id()))
}

/// Puts the finished `temp` in place of `dest`, giving it the mode the old file had. If anything
/// fails the temporary file is removed and the old file is as it was.
pub fn finish(temp: &Path, dest: &Path) -> Result<(), String> {
    let result = (|| {
        if let Ok(meta) = fs::metadata(dest) {
            fs::set_permissions(temp, meta.permissions()).map_err(|e| e.to_string())?;
        }
        fs::rename(temp, dest).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vista-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("a folder");
        dir
    }

    #[test]
    fn the_temporary_file_is_beside_the_destination() {
        let t = temp_for(Path::new("/a/b/report.pdf"));
        assert_eq!(t.parent(), Some(Path::new("/a/b")));
        assert!(t
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with(".report.pdf.")));
    }

    #[test]
    fn finishing_replaces_the_file_and_keeps_its_mode() {
        use std::os::unix::fs::PermissionsExt;
        let dir = folder("finish");
        let dest = dir.join("a.txt");
        fs::write(&dest, "old").expect("the old file");
        fs::set_permissions(&dest, fs::Permissions::from_mode(0o600)).expect("a mode");
        let temp = temp_for(&dest);
        fs::write(&temp, "new").expect("the new file");
        finish(&temp, &dest).expect("replaced");
        assert_eq!(fs::read_to_string(&dest).expect("read"), "new");
        let mode = fs::metadata(&dest).expect("meta").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert!(!temp.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_finish_leaves_the_old_file_and_no_leftover() {
        let dir = folder("fail");
        let dest = dir.join("missing-folder").join("a.txt");
        let temp = dir.join("temp.tmp");
        fs::write(&temp, "new").expect("the new file");
        assert!(finish(&temp, &dest).is_err());
        assert!(!temp.exists(), "the temporary file is removed");
        let _ = fs::remove_dir_all(&dir);
    }
}
