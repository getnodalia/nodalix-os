//! Pictures in notes: files kept in a folder beside the note, and the Markdown that shows them,
//! `![words](adjuntos/picture.png)` or `![[picture.png]]`.

use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

/// The folders that hold what notes show, in the languages the app is in. They are not notebooks.
pub const FOLDERS: [&str; 2] = ["adjuntos", "attachments"];

/// The files that can be shown.
const PICTURES: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "svg"];

pub fn is_picture(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| PICTURES.iter().any(|p| e.eq_ignore_ascii_case(p)))
}

/// The picture a line shows, when the line is nothing else: the address as it is written.
pub fn picture(line: &str) -> Option<&str> {
    let line = line.trim();
    let inside = line.strip_prefix("![[").and_then(|l| l.strip_suffix("]]"));
    let address = match inside {
        Some(name) => name.split('|').next()?,
        None => {
            let rest = line.strip_prefix("![")?.strip_suffix(')')?;
            let (words, address) = rest.split_once("](")?;
            if words.contains(']') {
                return None;
            }
            address
        }
    };
    let address = address.trim().trim_start_matches('<').trim_end_matches('>');
    (!address.is_empty() && !address.contains("]]") && is_picture(Path::new(address)))
        .then_some(address)
}

/// The file `address` means for a note in `dir`. Only files beside the note: nothing is fetched
/// and nothing outside is reached.
pub fn file(dir: &Path, address: &str) -> Option<PathBuf> {
    if address.contains("://") {
        return None;
    }
    let address = address.replace("%20", " ");
    let path = Path::new(&address);
    if !path
        .components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return None;
    }
    let direct = dir.join(path);
    if direct.is_file() {
        return Some(direct);
    }
    // `![[picture.png]]` names the file alone.
    FOLDERS
        .iter()
        .map(|f| dir.join(f).join(path))
        .find(|p| p.is_file())
}

/// Keeps `bytes` as a new file for a note in `dir`, in `folder`, and returns the Markdown that
/// shows it.
pub fn keep(dir: &Path, folder: &str, name: &str, bytes: &[u8]) -> io::Result<String> {
    let into = dir.join(folder);
    fs::create_dir_all(&into)?;
    let name = Path::new(name);
    let extension = name
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("png")
        .to_lowercase();
    // Spaces and brackets would end the address early.
    let stem: String = name
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '-'
            }
        })
        .take(60)
        .collect();
    let stem = if stem.is_empty() { "imagen" } else { &stem };
    let mut file = format!("{stem}.{extension}");
    let mut number = 2;
    let mut target = loop {
        match fs::File::options()
            .write(true)
            .create_new(true)
            .open(into.join(&file))
        {
            Ok(target) => break target,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                file = format!("{stem}-{number}.{extension}");
                number += 1;
            }
            Err(error) => return Err(error),
        }
    };
    target.write_all(bytes)?;
    target.sync_all()?;
    Ok(format!("![]({folder}/{file})"))
}

/// Copies what a note in `from` shows, so that it still does in `to`. What is there already stays.
pub fn carry(text: &str, from: &Path, to: &Path) -> io::Result<()> {
    for address in text.lines().filter_map(picture) {
        let Some(source) = file(from, address) else {
            continue;
        };
        let Ok(relative) = source.strip_prefix(from) else {
            continue;
        };
        let target = to.join(relative);
        if target.exists() {
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(&source, &target)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_that_is_a_picture_is_told_apart() {
        assert_eq!(picture("![](adjuntos/a.png)"), Some("adjuntos/a.png"));
        assert_eq!(picture("  ![un mapa](<b c.JPG>) "), Some("b c.JPG"));
        assert_eq!(picture("![[foto.webp|300]]"), Some("foto.webp"));
        assert_eq!(picture("ver ![](a.png)"), None);
        assert_eq!(picture("![](a.pdf)"), None);
        assert_eq!(picture("[](a.png)"), None);
    }

    #[test]
    fn pictures_are_kept_beside_the_note_and_go_with_it() {
        let root = std::env::temp_dir().join(format!("notas-attach-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (from, to) = (root.join("a"), root.join("b"));
        fs::create_dir_all(&from).unwrap();
        let first = keep(&from, "adjuntos", "Mi foto (1).PNG", b"one").unwrap();
        assert_eq!(first, "![](adjuntos/Mi-foto--1-.png)");
        let second = keep(&from, "adjuntos", "Mi foto (1).PNG", b"two").unwrap();
        assert_eq!(second, "![](adjuntos/Mi-foto--1--2.png)");
        let address = picture(&first).unwrap();
        assert!(file(&from, address).is_some());
        assert!(file(&from, "Mi-foto--1-.png").is_some());
        assert_eq!(file(&from, "../a/adjuntos/Mi-foto--1-.png"), None);
        assert_eq!(file(&from, "/etc/x.png"), None);
        assert_eq!(file(&from, "https://a.b/x.png"), None);
        carry(&format!("x\n{first}\n"), &from, &to).unwrap();
        assert_eq!(fs::read(to.join(address)).unwrap(), b"one");
        fs::remove_dir_all(root).unwrap();
    }
}
