//! Where a shell says it is. Shells report their folder with the OSC 7 escape, as a
//! `file://host/path` URI that VTE hands over unchanged.

use std::path::{Path, PathBuf};

/// The folder a `file://` URI names, with its percent escapes undone. Anything that is not a
/// `file` URI, or that does not decode to an absolute path, is `None`.
pub fn from_uri(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    // `file:///home/x` has an empty host; `file://host/home/x` names one. Only the path counts.
    let path = &rest[rest.find('/')?..];
    let bytes = unescape(path)?;
    if bytes.contains(&0) {
        return None;
    }
    use std::os::unix::ffi::OsStringExt;
    let path = PathBuf::from(std::ffi::OsString::from_vec(bytes));
    path.is_absolute().then_some(path)
}

fn unescape(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = text.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    Some(out)
}

/// A short name for a folder in a tab: `~` for the home folder, otherwise the last part.
pub fn short_name(dir: &Path, home: Option<&Path>) -> String {
    if home == Some(dir) {
        return "~".to_string();
    }
    match dir.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => "/".to_string(),
    }
}

/// The folder as the user would type it: `~/Documents` under the home folder.
pub fn display(dir: &Path, home: Option<&Path>) -> String {
    if let Some(home) = home {
        if let Ok(rest) = dir.strip_prefix(home) {
            return if rest.as_os_str().is_empty() {
                "~".to_string()
            } else {
                format!("~/{}", rest.display())
            };
        }
    }
    dir.display().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_uris() {
        assert_eq!(from_uri("file:///home/x"), Some(PathBuf::from("/home/x")));
        assert_eq!(
            from_uri("file://pc/home/a%20b"),
            Some(PathBuf::from("/home/a b"))
        );
        assert_eq!(from_uri("file:///caf%C3%A9"), Some(PathBuf::from("/café")));
    }

    #[test]
    fn refuses_what_is_not_a_path() {
        assert_eq!(from_uri("http://x/y"), None);
        assert_eq!(from_uri("file://nohost"), None);
        assert_eq!(from_uri("file:///a%2"), None);
        assert_eq!(from_uri("file:///a%zz"), None);
        assert_eq!(from_uri("file:///a%00b"), None);
        assert_eq!(from_uri(""), None);
    }

    #[test]
    fn names_for_tabs() {
        let home = Path::new("/home/ana");
        assert_eq!(short_name(home, Some(home)), "~");
        assert_eq!(short_name(Path::new("/home/ana/src"), Some(home)), "src");
        assert_eq!(short_name(Path::new("/"), Some(home)), "/");
        assert_eq!(display(Path::new("/home/ana/src"), Some(home)), "~/src");
        assert_eq!(display(Path::new("/etc"), Some(home)), "/etc");
        assert_eq!(display(home, Some(home)), "~");
    }
}
