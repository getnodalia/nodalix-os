//! Reading the folder, and writing notes without losing any.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::{attach, links, markdown, table};

/// A note larger than this is listed but not opened.
pub const LIMIT: u64 = 2 * 1024 * 1024;
/// Notes read from one folder, at most.
const MOST: usize = 5000;

#[derive(Clone, Debug)]
pub struct Note {
    pub path: PathBuf,
    /// The subfolder it is in; empty at the top.
    pub folder: String,
    pub title: String,
    /// The first words after the title.
    pub snippet: String,
    pub modified: SystemTime,
    /// The names of the notes it links to.
    pub links: Vec<String>,
    /// The whole text in lower case, for searching.
    folded: String,
    pub too_big: bool,
}

impl Note {
    /// Every word of the query is somewhere in the note.
    pub fn matches(&self, query: &str) -> bool {
        query
            .to_lowercase()
            .split_whitespace()
            .all(|word| self.folded.contains(word))
    }
}

/// A line of Markdown as the words it shows.
fn plain(line: &str) -> &str {
    let line = line.trim();
    let line = line.trim_start_matches('#').trim_start();
    let line = line.strip_prefix("> ").unwrap_or(line);
    for marker in ["- [ ] ", "- [x] ", "- [X] ", "- ", "* "] {
        if let Some(rest) = line.strip_prefix(marker) {
            return rest.trim();
        }
    }
    line
}

/// The words of a line without the signs that style them.
fn words(line: &str) -> String {
    let marks: Vec<(usize, usize)> = markdown::spans(line)
        .into_iter()
        .filter(|s| s.2 == markdown::Style::Mark)
        .map(|s| (s.0, s.1))
        .collect();
    let text: String = line
        .chars()
        .enumerate()
        .filter(|(at, _)| !marks.iter().any(|(a, b)| (*a..*b).contains(at)))
        .map(|(_, c)| c)
        .collect();
    text.trim().to_string()
}

/// The lines of a note that say something, as they read.
fn lines(text: &str) -> impl Iterator<Item = String> + '_ {
    text.lines()
        .filter(|l| attach::picture(l).is_none())
        .map(|l| match table::words(l) {
            Some(cells) => words(&cells),
            None => words(plain(l)),
        })
        .filter(|l| !l.is_empty())
}

/// The title is the first line with words in it.
pub fn title_of(text: &str) -> Option<String> {
    lines(text).next()
}

fn snippet_of(text: &str) -> String {
    lines(text)
        .nth(1)
        .unwrap_or_default()
        .chars()
        .take(120)
        .collect()
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn is_note(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("txt"))
}

fn hidden(name: &std::ffi::OsStr) -> bool {
    name.to_string_lossy().starts_with('.')
}

fn read_note(path: PathBuf, folder: &str) -> Option<Note> {
    let meta = fs::metadata(&path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let too_big = meta.len() > LIMIT;
    let text = if too_big {
        String::new()
    } else {
        String::from_utf8_lossy(&fs::read(&path).ok()?).into_owned()
    };
    let title = title_of(&text)
        .map(|t| t.chars().take(100).collect())
        .unwrap_or_else(|| stem(&path));
    Some(Note {
        snippet: snippet_of(&text),
        links: links::names(&text),
        folded: format!("{}\n{}", title.to_lowercase(), text.to_lowercase()),
        title,
        folder: folder.to_string(),
        modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        path,
        too_big,
    })
}

/// The notebooks and the notes, newest first. Hidden files are left alone.
pub fn scan(root: &Path) -> io::Result<(Vec<String>, Vec<Note>)> {
    let mut folders = Vec::new();
    let mut notes = Vec::new();
    for entry in fs::read_dir(root)? {
        let Ok(entry) = entry else { continue };
        if hidden(&entry.file_name()) {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if attach::FOLDERS.contains(&name.as_str()) {
                continue;
            }
            if let Ok(inside) = fs::read_dir(&path) {
                notes.extend(
                    inside
                        .flatten()
                        .filter(|e| !hidden(&e.file_name()) && is_note(&e.path()))
                        .take(MOST)
                        .filter_map(|e| read_note(e.path(), &name)),
                );
            }
            folders.push(name);
        } else if is_note(&path) && notes.len() < MOST {
            notes.extend(read_note(path, ""));
        }
    }
    folders.sort_by_key(|f| f.to_lowercase());
    notes.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| a.path.cmp(&b.path))
    });
    Ok((folders, notes))
}

/// A title as a file name: nothing that a file system or a cloud refuses.
pub fn file_name(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| {
            if c.is_control() || "/\\:*?\"<>|".contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let mut name = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    // Room for " 99.md" within the 255 bytes a name can have.
    while name.len() > 120 {
        name.pop();
    }
    name.trim_matches(['.', ' ']).to_string()
}

/// A path in `dir` for `name` that nothing has, adding a number if needed.
pub fn free_path(dir: &Path, name: &str) -> PathBuf {
    let mut path = dir.join(format!("{name}.md"));
    let mut number = 2;
    while path.symlink_metadata().is_ok() {
        path = dir.join(format!("{name} {number}.md"));
        number += 1;
    }
    path
}

/// Writes the file whole or not at all.
fn write(path: &Path, text: &str) -> io::Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let temporary = dir.join(format!(".{}.{}.saving", stem(path), std::process::id()));
    let result = (|| {
        let mut file = fs::File::create(&temporary)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::rename(&temporary, path)
    })();
    if result.is_err() {
        // What is left of the attempt is of no use; the note itself was not touched.
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// A note that is open for editing.
#[derive(Clone, Debug)]
pub struct Open {
    pub path: PathBuf,
    /// The text as it is on disk, as far as is known.
    pub saved: String,
    /// The file name follows the title, until someone names it otherwise.
    follows_title: bool,
}

/// How a save went.
#[derive(Debug, PartialEq, Eq)]
pub enum Saved {
    Written,
    /// The file had been changed by something else: that version stays, and this one was written
    /// beside it, where it is now open.
    Beside(PathBuf),
}

impl Open {
    pub fn read(path: PathBuf) -> io::Result<Self> {
        if fs::metadata(&path)?.len() > LIMIT {
            return Err(io::Error::other("too big"));
        }
        let saved = String::from_utf8(fs::read(&path)?)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "not UTF-8"))?;
        let follows_title = title_of(&saved)
            .map(|title| file_name(&title))
            .is_none_or(|name| name_follows(&stem(&path), &name));
        Ok(Self {
            path,
            saved,
            follows_title,
        })
    }

    /// A new, empty note in `dir`.
    pub fn create(dir: &Path, untitled: &str) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let path = free_path(dir, &file_name(untitled));
        fs::File::options()
            .write(true)
            .create_new(true)
            .open(&path)?;
        Ok(Self {
            path,
            saved: String::new(),
            follows_title: true,
        })
    }

    /// Saves `text`, keeping the file named after its title. `conflict` marks the name of the
    /// copy made when the file changed underneath.
    pub fn save(&mut self, text: &str, conflict: &str) -> io::Result<Saved> {
        if text == self.saved {
            return Ok(Saved::Written);
        }
        let dir = self
            .path
            .parent()
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        match fs::read(&self.path) {
            Ok(on_disk) if on_disk != self.saved.as_bytes() && on_disk != text.as_bytes() => {
                let name = format!("{} ({conflict})", stem(&self.path));
                let beside = free_path(&dir, &name);
                write(&beside, text)?;
                self.path.clone_from(&beside);
                self.saved = text.to_string();
                self.follows_title = false;
                return Ok(Saved::Beside(beside));
            }
            // Removed or moved away meanwhile: writing it again loses nothing.
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => fs::create_dir_all(&dir)?,
            Err(error) => return Err(error),
        }
        write(&self.path, text)?;
        self.saved = text.to_string();
        if self.follows_title {
            self.rename_to_title(&dir);
        }
        Ok(Saved::Written)
    }

    fn rename_to_title(&mut self, dir: &Path) {
        let Some(name) = title_of(&self.saved)
            .map(|title| file_name(&title))
            .filter(|n| !n.is_empty())
        else {
            return;
        };
        if name_follows(&stem(&self.path), &name) {
            return;
        }
        let to = free_path(dir, &name);
        // A note that cannot be renamed keeps its name; its text is already saved.
        if fs::rename(&self.path, &to).is_ok() {
            self.path = to;
        }
    }
}

/// Whether `stem` is `name`, or `name` with the number that tells two apart.
fn name_follows(stem: &str, name: &str) -> bool {
    stem == name
        || stem
            .strip_prefix(name)
            .and_then(|rest| rest.strip_prefix(' '))
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

/// A new notebook.
pub fn create_folder(root: &Path, name: &str) -> io::Result<PathBuf> {
    let name = file_name(name);
    if name.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "no name"));
    }
    let path = root.join(name);
    fs::create_dir(&path)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("notas-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn titles_read_without_their_signs() {
        assert_eq!(
            title_of("# **Plan** del [[Viaje]]\n").as_deref(),
            Some("Plan del Viaje")
        );
        assert_eq!(title_of("- [ ] [[a|b]]").as_deref(), Some("b"));
    }

    #[test]
    fn folders_and_notes_are_listed_and_searched() {
        let dir = Dir::new("scan");
        fs::write(dir.0.join("a.md"), "# Lista\n\n- [ ] Pan integral\n").unwrap();
        fs::create_dir(dir.0.join("Viajes")).unwrap();
        fs::write(dir.0.join("Viajes/roma.txt"), "Roma\nColiseo").unwrap();
        fs::write(dir.0.join(".hidden.md"), "no").unwrap();
        fs::write(dir.0.join("photo.png"), "no").unwrap();
        let (folders, mut notes) = scan(&dir.0).unwrap();
        assert_eq!(folders, ["Viajes"]);
        notes.sort_by(|a, b| a.title.cmp(&b.title));
        let got: Vec<_> = notes
            .iter()
            .map(|n| (n.title.as_str(), n.snippet.as_str(), n.folder.as_str()))
            .collect();
        assert_eq!(
            got,
            [("Lista", "Pan integral", ""), ("Roma", "Coliseo", "Viajes")]
        );
        assert!(notes[0].matches("PAN lista"));
        assert!(!notes[0].matches("pan leche"));
    }

    #[test]
    fn a_new_note_takes_its_name_from_its_title() {
        let dir = Dir::new("name");
        let mut note = Open::create(&dir.0, "New note").unwrap();
        note.save("Compra / semana: 1\nPan", "conflict").unwrap();
        assert_eq!(note.path, dir.0.join("Compra semana 1.md"));
        note.save("Otra cosa\nPan", "conflict").unwrap();
        assert_eq!(note.path, dir.0.join("Otra cosa.md"));
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    }

    #[test]
    fn a_file_named_by_hand_keeps_its_name() {
        let dir = Dir::new("kept");
        fs::write(dir.0.join("diary.md"), "Monday\n").unwrap();
        let mut note = Open::read(dir.0.join("diary.md")).unwrap();
        note.save("Tuesday\n", "conflict").unwrap();
        assert_eq!(note.path, dir.0.join("diary.md"));
    }

    #[test]
    fn two_notes_with_one_title_do_not_overwrite_each_other() {
        let dir = Dir::new("twice");
        let mut first = Open::create(&dir.0, "New note").unwrap();
        first.save("Same\none", "c").unwrap();
        let mut second = Open::create(&dir.0, "New note").unwrap();
        second.save("Same\ntwo", "c").unwrap();
        second.save("Same\ntwo more", "c").unwrap();
        assert_eq!(second.path, dir.0.join("Same 2.md"));
        assert_eq!(fs::read_to_string(&first.path).unwrap(), "Same\none");
    }

    #[test]
    fn a_change_made_elsewhere_is_not_written_over() {
        let dir = Dir::new("conflict");
        fs::write(dir.0.join("n.md"), "old").unwrap();
        let mut note = Open::read(dir.0.join("n.md")).unwrap();
        fs::write(dir.0.join("n.md"), "theirs").unwrap();
        let saved = note.save("mine", "conflict").unwrap();
        assert_eq!(saved, Saved::Beside(dir.0.join("n (conflict).md")));
        assert_eq!(fs::read_to_string(dir.0.join("n.md")).unwrap(), "theirs");
        assert_eq!(fs::read_to_string(&note.path).unwrap(), "mine");
    }

    #[test]
    fn names_are_safe() {
        assert_eq!(file_name("../..hidden"), "hidden");
        assert_eq!(file_name("a\nb\t c"), "a b c");
        assert!(file_name(&"ñ".repeat(200)).len() <= 120);
        assert_eq!(file_name("///"), "");
    }
}
