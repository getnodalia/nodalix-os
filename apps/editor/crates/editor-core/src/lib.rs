//! What the text editor does with files without drawing anything: read one as UTF-8 without
//! losing its line endings, notice when it changed behind the editor's back, and save without
//! ever leaving half a file.

pub mod buffer;
pub mod highlight;
pub mod layout;
pub mod tabs;

use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::time::SystemTime;

/// Files bigger than this are not opened for editing: a text editor is not a hex editor, and the
/// whole text is held in memory (twice, while it is being converted).
pub const MAX_SIZE: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineEnding {
    #[default]
    Lf,
    CrLf,
}

impl LineEnding {
    pub fn label(self) -> &'static str {
        match self {
            Self::Lf => "LF",
            Self::CrLf => "CRLF",
        }
    }
}

#[derive(Debug)]
pub enum LoadError {
    Io(io::Error),
    TooBig(u64),
    /// Not UTF-8 text (an image, a program, text in an old encoding…).
    NotText,
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::TooBig(_) => f.write_str("too big"),
            Self::NotText => f.write_str("not text"),
        }
    }
}

impl std::error::Error for LoadError {}

impl From<io::Error> for LoadError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// A file read for editing. The text has `\n` line ends whatever the file had; [`Loaded::ending`]
/// brings the file's own back on saving.
#[derive(Debug, PartialEq)]
pub struct Loaded {
    pub text: String,
    pub ending: LineEnding,
    pub bom: bool,
    pub modified: Option<SystemTime>,
}

pub fn load(path: &Path) -> Result<Loaded, LoadError> {
    let meta = fs::metadata(path)?;
    if !meta.is_file() {
        return Err(LoadError::Io(io::Error::other("not a regular file")));
    }
    if meta.len() > MAX_SIZE {
        return Err(LoadError::TooBig(meta.len()));
    }
    let bytes = fs::read(path)?;
    let mut loaded = decode(&bytes)?;
    loaded.modified = meta.modified().ok();
    Ok(loaded)
}

/// The text of `bytes`, if it is UTF-8 (with or without a byte-order mark).
pub fn decode(bytes: &[u8]) -> Result<Loaded, LoadError> {
    let (bom, body) = match bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        Some(rest) => (true, rest),
        None => (false, bytes),
    };
    if body.contains(&0) {
        return Err(LoadError::NotText);
    }
    let text = std::str::from_utf8(body).map_err(|_| LoadError::NotText)?;
    let crlf = text.matches("\r\n").count();
    let lf = text.matches('\n').count() - crlf;
    // The ending most lines have; a tie (or no line ends) is LF.
    let ending = if crlf > lf {
        LineEnding::CrLf
    } else {
        LineEnding::Lf
    };
    let text = if crlf > 0 {
        text.replace("\r\n", "\n")
    } else {
        text.to_string()
    };
    Ok(Loaded {
        text,
        ending,
        bom,
        modified: None,
    })
}

/// The bytes that go to disk for `text`.
pub fn encode(text: &str, ending: LineEnding, bom: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() + 3);
    if bom {
        out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    }
    match ending {
        LineEnding::Lf => out.extend_from_slice(text.as_bytes()),
        LineEnding::CrLf => out.extend_from_slice(text.replace('\n', "\r\n").as_bytes()),
    }
    out
}

/// Whether the file is no longer the one that was read: another program saved it, or it is gone.
pub fn changed_on_disk(path: &Path, read_at: Option<SystemTime>) -> bool {
    match (fs::metadata(path).and_then(|m| m.modified()), read_at) {
        (Ok(now), Some(then)) => now != then,
        // Not there any more: saving would create it again, which is not a surprise.
        (Err(_), _) => false,
        // It had no time when read (a new file): it exists now, so someone made it.
        (Ok(_), None) => true,
    }
}

/// Writes `bytes` to `path` through a temporary file in the same folder, then renames it over, so
/// a crash or a full disk leaves the old file whole. The permissions of the old file are kept.
/// Returns the modification time of what was written.
pub fn save(path: &Path, bytes: &[u8]) -> io::Result<Option<SystemTime>> {
    // Through a link: write where it points, so the link stays a link.
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let dir = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = target
        .file_name()
        .ok_or_else(|| io::Error::other("no file name"))?;
    let temp = dir.join(format!(
        ".{}.nodalix-editor-{}.tmp",
        name.to_string_lossy(),
        std::process::id()
    ));
    // A file that is there keeps its permissions. The temporary file is created with them (never
    // wider, so a private file is not readable by others for a moment) and given them exactly
    // afterwards, since the umask may have taken some away. A new file gets what the umask says.
    let existing = fs::metadata(&target)
        .ok()
        .map(|m| m.permissions().mode() & 0o7777);
    let result = (|| {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        if let Some(mode) = existing {
            options.mode(mode & 0o777);
        }
        let mut file = options.open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        if let Some(mode) = existing {
            fs::set_permissions(&temp, fs::Permissions::from_mode(mode))?;
        }
        fs::rename(&temp, &target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result?;
    Ok(fs::metadata(&target).and_then(|m| m.modified()).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("editor-core-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn line_endings_are_kept() {
        let l = decode(b"a\r\nb\r\nc").unwrap();
        assert_eq!(l.ending, LineEnding::CrLf);
        assert_eq!(l.text, "a\nb\nc");
        assert_eq!(encode(&l.text, l.ending, l.bom), b"a\r\nb\r\nc");
        let l = decode(b"a\nb\n").unwrap();
        assert_eq!(l.ending, LineEnding::Lf);
        assert_eq!(encode(&l.text, l.ending, l.bom), b"a\nb\n");
    }

    #[test]
    fn the_majority_decides() {
        assert_eq!(decode(b"a\r\nb\nc\n").unwrap().ending, LineEnding::Lf);
        assert_eq!(decode(b"a\r\nb\r\nc\n").unwrap().ending, LineEnding::CrLf);
        assert_eq!(decode(b"").unwrap().ending, LineEnding::Lf);
    }

    #[test]
    fn a_byte_order_mark_is_kept() {
        let l = decode(b"\xEF\xBB\xBFhola").unwrap();
        assert!(l.bom);
        assert_eq!(l.text, "hola");
        assert_eq!(encode("hola", LineEnding::Lf, true), b"\xEF\xBB\xBFhola");
    }

    #[test]
    fn what_is_not_text_is_refused() {
        assert!(matches!(decode(b"\x00\x01\x02"), Err(LoadError::NotText)));
        assert!(matches!(decode(b"caf\xE9"), Err(LoadError::NotText)));
        assert!(matches!(
            decode(&[0xFF, 0xFE, b'a', 0]),
            Err(LoadError::NotText)
        ));
    }

    #[test]
    fn save_and_load_round_trip_with_permissions() {
        let dir = temp("save");
        let file = dir.join("a.txt");
        fs::write(&file, "old").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        let time = save(&file, b"new text\n").unwrap();
        assert!(time.is_some());
        let l = load(&file).unwrap();
        assert_eq!(l.text, "new text\n");
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
        // No temporary file is left.
        let left: Vec<_> = fs::read_dir(&dir).unwrap().flatten().collect();
        assert_eq!(left.len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn saving_through_a_link_keeps_the_link() {
        let dir = temp("link");
        let real = dir.join("real.txt");
        let link = dir.join("link.txt");
        fs::write(&real, "x").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        save(&link, b"y").unwrap();
        assert!(fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(fs::read_to_string(&real).unwrap(), "y");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_new_file_is_created() {
        let dir = temp("new");
        let file = dir.join("fresh.txt");
        save(&file, b"hi").unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "hi");
        // Whatever the umask says for a new file, but never executable.
        let mode = fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode & 0o111, 0);
        assert_eq!(mode & 0o600, 0o600);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn saving_into_a_missing_folder_fails_cleanly() {
        let dir = temp("missing");
        assert!(save(&dir.join("no").join("a.txt"), b"x").is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_change_behind_our_back_is_noticed() {
        let dir = temp("changed");
        let file = dir.join("a.txt");
        fs::write(&file, "1").unwrap();
        let loaded = load(&file).unwrap();
        assert!(!changed_on_disk(&file, loaded.modified));
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(&file, "2").unwrap();
        assert!(changed_on_disk(&file, loaded.modified));
        assert!(!changed_on_disk(&dir.join("gone"), loaded.modified));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn folders_and_missing_files_are_errors() {
        let dir = temp("errors");
        assert!(matches!(load(&dir), Err(LoadError::Io(_))));
        assert!(matches!(load(&dir.join("nope")), Err(LoadError::Io(_))));
        let _ = fs::remove_dir_all(&dir);
    }
}
