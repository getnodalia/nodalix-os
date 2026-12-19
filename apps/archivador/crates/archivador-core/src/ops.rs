//! Changing files: new folders, renaming, copying, moving and deleting.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::names::{unique_path, validate, NameError};

fn invalid(error: NameError) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        match error {
            NameError::Empty => "the name is empty",
            NameError::HasSlash => "a name cannot contain /",
            NameError::Reserved => "that name is reserved",
        },
    )
}

/// Makes a folder called `name` in `dir`, or `name (2)`… when that is taken.
pub fn create_folder(dir: &Path, name: &str) -> io::Result<PathBuf> {
    let name = validate(name).map_err(invalid)?;
    let path = unique_path(dir, name);
    fs::create_dir(&path)?;
    Ok(path)
}

/// Makes an empty file called `name` in `dir`, or `name (2)`… when that is taken. Never replaces
/// a file.
pub fn create_file(dir: &Path, name: &str) -> io::Result<PathBuf> {
    let name = validate(name).map_err(invalid)?;
    let path = unique_path(dir, name);
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    Ok(path)
}

/// Copies `source` next to itself as `name copy.ext` (`word` is "copy" in the user's language),
/// and says where the copy is.
pub fn duplicate(source: &Path, word: &str) -> io::Result<PathBuf> {
    let name = source
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?
        .to_string_lossy()
        .into_owned();
    let dir = source.parent().unwrap_or(Path::new("."));
    let target = crate::names::copy_path(dir, &name, word);
    copy(source, &target)?;
    Ok(target)
}

/// Gives `path` a new name in the same folder. A name that is taken is an error, never an
/// overwrite.
pub fn rename(path: &Path, new_name: &str) -> io::Result<PathBuf> {
    let new_name = validate(new_name).map_err(invalid)?;
    let target = path.with_file_name(new_name);
    if target == path {
        return Ok(target);
    }
    if target.symlink_metadata().is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "there is already a file with that name",
        ));
    }
    fs::rename(path, &target)?;
    Ok(target)
}

/// Copies a file, a folder with everything in it, or a link (as a link) to `target`, which must
/// not exist. A folder cannot be copied into itself. Inside a folder, sockets, pipes and devices
/// are left out: they are not data, and `copy` would refuse them and stop the whole copy.
pub fn copy(source: &Path, target: &Path) -> io::Result<()> {
    if target.starts_with(source) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a folder cannot be copied into itself",
        ));
    }
    if !is_copyable(&source.symlink_metadata()?) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a socket, pipe or device cannot be copied",
        ));
    }
    copy_tree(source, target)
}

fn is_copyable(meta: &fs::Metadata) -> bool {
    let kind = meta.file_type();
    kind.is_file() || kind.is_dir() || kind.is_symlink()
}

fn copy_tree(source: &Path, target: &Path) -> io::Result<()> {
    let meta = source.symlink_metadata()?;
    if meta.file_type().is_symlink() {
        std::os::unix::fs::symlink(fs::read_link(source)?, target)
    } else if meta.is_dir() {
        fs::create_dir(target)?;
        for child in fs::read_dir(source)? {
            let child = child?;
            // A special file is not data; leave it out rather than fail the whole folder.
            if child.metadata().is_ok_and(|m| is_copyable(&m)) || child.path().is_symlink() {
                copy_tree(&child.path(), &target.join(child.file_name()))?;
            }
        }
        // Last: a folder that cannot be written to could not take its own files before.
        fs::set_permissions(target, meta.permissions())
    } else {
        fs::copy(source, target).map(|_| ())
    }
}

/// Moves `source` to `target`, which must not exist. Across drives it copies, then deletes.
pub fn move_to(source: &Path, target: &Path) -> io::Result<()> {
    if target.starts_with(source) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a folder cannot be moved into itself",
        ));
    }
    match fs::rename(source, target) {
        Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {
            copy(source, target)?;
            delete(source)
        }
        other => other,
    }
}

/// Deletes for good; a link is removed without touching what it points at.
pub fn delete(path: &Path) -> io::Result<()> {
    if path.symlink_metadata()?.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

/// What a file or folder takes up: the bytes of every regular file inside it, and how many files
/// that is. Links are counted as themselves, never followed, so a link back up the tree cannot
/// make the walk endless. Entries that cannot be read are skipped.
pub fn tree_size(path: &Path) -> (u64, u64) {
    let mut total = (0, 0);
    let mut pending = vec![path.to_path_buf()];
    while let Some(next) = pending.pop() {
        let Ok(meta) = next.symlink_metadata() else {
            continue;
        };
        if meta.is_dir() {
            if let Ok(children) = fs::read_dir(&next) {
                pending.extend(children.flatten().map(|c| c.path()));
            }
        } else {
            total.0 += meta.len();
            total.1 += 1;
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("archivador-ops-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_folder_without_write_permission_is_copied_with_its_files() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp("readonly");
        let source = dir.join("src");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("a"), "A").unwrap();
        fs::set_permissions(&source, fs::Permissions::from_mode(0o555)).unwrap();
        copy(&source, &dir.join("copy")).unwrap();
        assert_eq!(fs::read_to_string(dir.join("copy/a")).unwrap(), "A");
        let mode = fs::metadata(dir.join("copy")).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o555);
        // So the test can clean up.
        fs::set_permissions(&source, fs::Permissions::from_mode(0o755)).unwrap();
        fs::set_permissions(dir.join("copy"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn special_files_in_a_folder_are_left_out() {
        let dir = temp("special");
        let source = dir.join("src");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("a"), "A").unwrap();
        let fifo = std::ffi::CString::new(source.join("pipe").to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o600) }, 0);
        copy(&source, &dir.join("copy")).unwrap();
        assert!(dir.join("copy/a").is_file());
        assert!(!dir.join("copy/pipe").exists());
        // On its own it is an error, not a copy that silently did nothing.
        assert!(copy(&source.join("pipe"), &dir.join("pipe-copy")).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn new_folders_never_collide() {
        let dir = temp("new");
        assert_eq!(
            create_folder(&dir, "Untitled").unwrap(),
            dir.join("Untitled")
        );
        assert_eq!(
            create_folder(&dir, "Untitled").unwrap(),
            dir.join("Untitled (2)")
        );
        assert!(create_folder(&dir, "").is_err());
        assert!(create_folder(&dir, "a/b").is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn rename_refuses_to_overwrite() {
        let dir = temp("rename");
        fs::write(dir.join("a"), "A").unwrap();
        fs::write(dir.join("b"), "B").unwrap();
        let error = rename(&dir.join("a"), "b").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(dir.join("b")).unwrap(), "B");
        assert_eq!(rename(&dir.join("a"), "c").unwrap(), dir.join("c"));
        assert!(!dir.join("a").exists());
        assert_eq!(rename(&dir.join("c"), "c").unwrap(), dir.join("c"));
        assert!(rename(&dir.join("c"), "x/y").is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_folder_is_copied_whole_with_its_links() {
        let dir = temp("copy");
        fs::create_dir_all(dir.join("src/inner")).unwrap();
        fs::write(dir.join("src/inner/f.txt"), "data").unwrap();
        std::os::unix::fs::symlink("inner/f.txt", dir.join("src/link")).unwrap();
        copy(&dir.join("src"), &dir.join("dst")).unwrap();
        assert_eq!(
            fs::read_to_string(dir.join("dst/inner/f.txt")).unwrap(),
            "data"
        );
        assert!(dir
            .join("dst/link")
            .symlink_metadata()
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(
            fs::read_link(dir.join("dst/link")).unwrap(),
            Path::new("inner/f.txt")
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_folder_cannot_go_into_itself() {
        let dir = temp("self");
        fs::create_dir_all(dir.join("a")).unwrap();
        assert!(copy(&dir.join("a"), &dir.join("a/b")).is_err());
        assert!(move_to(&dir.join("a"), &dir.join("a/b")).is_err());
        assert!(dir.join("a").is_dir());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn moving_deleting_and_links() {
        let dir = temp("move");
        fs::write(dir.join("a"), "A").unwrap();
        move_to(&dir.join("a"), &dir.join("b")).unwrap();
        assert!(!dir.join("a").exists() && dir.join("b").exists());
        fs::create_dir_all(dir.join("real")).unwrap();
        fs::write(dir.join("real/keep"), "").unwrap();
        std::os::unix::fs::symlink(dir.join("real"), dir.join("link")).unwrap();
        // Deleting a link leaves what it points at alone.
        delete(&dir.join("link")).unwrap();
        assert!(dir.join("real/keep").exists() && !dir.join("link").exists());
        delete(&dir.join("real")).unwrap();
        assert!(!dir.join("real").exists());
        assert!(delete(&dir.join("missing")).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_folders_size_adds_up_what_is_inside_and_ignores_links() {
        let dir = temp("tree");
        fs::create_dir_all(dir.join("a/b")).unwrap();
        fs::write(dir.join("a/one"), "12345").unwrap();
        fs::write(dir.join("a/b/two"), "123").unwrap();
        std::os::unix::fs::symlink(&dir, dir.join("a/loop")).unwrap();
        let (bytes, files) = tree_size(&dir.join("a"));
        // The link counts as a file of its own, with the length of its target path.
        assert_eq!(files, 3);
        assert!(bytes >= 8);
        assert_eq!(tree_size(&dir.join("a/one")), (5, 1));
        assert_eq!(tree_size(&dir.join("missing")), (0, 0));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_new_file_is_empty_and_never_replaces_one() {
        let dir = temp("create-file");
        let first = create_file(&dir, "notes.txt").unwrap();
        assert_eq!(first, dir.join("notes.txt"));
        fs::write(&first, "keep me").unwrap();
        let second = create_file(&dir, "notes.txt").unwrap();
        assert_eq!(second, dir.join("notes (2).txt"));
        assert_eq!(fs::read_to_string(&first).unwrap(), "keep me");
        assert_eq!(fs::read(&second).unwrap(), b"");
        assert!(create_file(&dir, "a/b").is_err());
        assert!(create_file(&dir, "  ").is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_duplicate_sits_next_to_the_original() {
        let dir = temp("duplicate");
        let photo = dir.join("photo.png");
        fs::write(&photo, "P").unwrap();
        let one = duplicate(&photo, "copy").unwrap();
        assert_eq!(one, dir.join("photo copy.png"));
        let two = duplicate(&photo, "copy").unwrap();
        assert_eq!(two, dir.join("photo copy (2).png"));
        assert_eq!(fs::read_to_string(&two).unwrap(), "P");
        // A copy of a copy is still a copy of that file.
        assert_eq!(
            duplicate(&one, "copy").unwrap(),
            dir.join("photo copy copy.png")
        );
        // Folders come with what is in them.
        let folder = dir.join("docs");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("a.txt"), "A").unwrap();
        let copy = duplicate(&folder, "copia").unwrap();
        assert_eq!(copy, dir.join("docs copia"));
        assert_eq!(fs::read_to_string(copy.join("a.txt")).unwrap(), "A");
        assert!(duplicate(Path::new("/"), "copy").is_err());
        fs::remove_dir_all(&dir).unwrap();
    }
}
