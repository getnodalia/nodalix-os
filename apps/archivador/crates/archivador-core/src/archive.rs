//! Compressing and extracting with `bsdtar` (libarchive), which knows zip, tar, 7z and rar.
//!
//! libarchive refuses entries that would land outside the folder they are extracted into
//! (absolute paths, `..`, and paths through links), and each archive is extracted into a folder of
//! its own, so nothing that was already there is touched.

use std::fs;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::names::unique_path;
use crate::ops::{self, Progress};

const TOOL: &str = "bsdtar";

/// The endings that are extracted, longest first so that `.tar.gz` wins over `.gz`.
const ENDINGS: &[&str] = &[
    ".tar.gz", ".tar.xz", ".tar.bz2", ".tar.zst", ".tgz", ".txz", ".tbz2", ".tar", ".zip", ".7z",
    ".rar",
];

/// The name of an archive without its ending, when it is one that can be extracted.
pub fn stem(name: &str) -> Option<&str> {
    let lower = name.to_ascii_lowercase();
    ENDINGS
        .iter()
        .find(|ending| lower.ends_with(*ending) && name.len() > ending.len())
        .map(|ending| &name[..name.len() - ending.len()])
}

/// Runs `bsdtar`, stopping it when `progress` is cancelled. An error carries the last thing it
/// said.
fn run(command: &mut Command, progress: &Progress) -> io::Result<()> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    // Read as it goes: a chatty archive must not fill the pipe and stall.
    let mut errors = child.stderr.take();
    let said = std::thread::spawn(move || {
        let mut tail = Vec::new();
        let mut chunk = [0; 4096];
        while let Some(Ok(n @ 1..)) = errors.as_mut().map(|e| e.read(&mut chunk)) {
            tail.extend_from_slice(&chunk[..n]);
            let extra = tail.len().saturating_sub(2048);
            tail.drain(..extra);
        }
        String::from_utf8_lossy(&tail).into_owned()
    });
    loop {
        if progress.is_cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            return progress.check();
        }
        if let Some(status) = child.try_wait()? {
            if status.success() {
                return Ok(());
            }
            let said = said.join().unwrap_or_default();
            let line = said.lines().find(|l| !l.trim().is_empty()).unwrap_or(TOOL);
            return Err(io::Error::other(line.to_owned()));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Packs `files`, which are all in `dir`, into a new archive there called `name` (or `name (2)`…).
/// The ending of the name picks the format.
pub fn compress(
    dir: &Path,
    files: &[PathBuf],
    name: &str,
    progress: &Progress,
) -> io::Result<PathBuf> {
    let name = crate::names::validate(name)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "that name cannot be used"))?;
    if stem(name).is_none() || name.to_ascii_lowercase().ends_with(".rar") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the name must end in .zip, .7z, .tar.gz, .tar.xz or .tar.zst",
        ));
    }
    let target = unique_path(dir, name);
    let mut command = Command::new(TOOL);
    command.arg("-c").arg("-a").arg("-f").arg(&target);
    command.arg("-C").arg(dir);
    for file in files {
        let Some(name) = file.file_name() else {
            continue;
        };
        // `./` keeps a name that starts with `-` or `@` from being read as an option.
        command.arg(Path::new(".").join(name));
    }
    run(&mut command, progress).inspect_err(|_| {
        let _ = fs::remove_file(&target);
    })?;
    Ok(target)
}

/// Extracts `archive` next to itself and says where: what is inside, when it is a single file or
/// folder, or else a folder named after the archive.
pub fn extract(archive: &Path, progress: &Progress) -> io::Result<PathBuf> {
    let dir = archive.parent().unwrap_or(Path::new("."));
    let name = archive
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let folder = stem(name).unwrap_or(name);
    let working = unique_path(dir, &format!(".{folder}.extracting"));
    fs::create_dir(&working)?;
    let extracted = run(
        Command::new(TOOL)
            .arg("-x")
            .arg("-f")
            .arg(archive)
            .arg("-C")
            .arg(&working),
        progress,
    )
    .and_then(|()| {
        let inside: Vec<_> = fs::read_dir(&working)?.collect::<io::Result<_>>()?;
        match inside.as_slice() {
            [one] => {
                let target = unique_path(dir, &one.file_name().to_string_lossy());
                ops::move_to(&one.path(), &target)?;
                fs::remove_dir(&working)?;
                Ok(target)
            }
            _ => {
                let target = unique_path(dir, folder);
                ops::move_to(&working, &target)?;
                Ok(target)
            }
        }
    });
    extracted.inspect_err(|_| {
        let _ = ops::delete(&working);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("archivador-archive-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn has_tool() -> bool {
        Command::new(TOOL).arg("--version").output().is_ok()
    }

    #[test]
    fn archive_names_lose_their_whole_ending() {
        assert_eq!(stem("a.tar.gz"), Some("a"));
        assert_eq!(stem("Photos.ZIP"), Some("Photos"));
        assert_eq!(stem("a.gz"), None);
        assert_eq!(stem(".zip"), None);
        assert_eq!(stem("notes.txt"), None);
    }

    #[test]
    fn what_is_compressed_comes_out_again() {
        // The package depends on libarchive; a machine that builds it may not have the tool.
        if !has_tool() {
            eprintln!("skipped: no {TOOL}");
            return;
        }
        let dir = temp("round");
        fs::create_dir(dir.join("folder")).unwrap();
        fs::write(dir.join("folder/a"), "A").unwrap();
        fs::write(dir.join("@b"), "B").unwrap();
        let progress = Progress::default();
        let files = [dir.join("folder"), dir.join("@b")];
        let zip = compress(&dir, &files, "both.zip", &progress).unwrap();
        // Two things inside: they come out in a folder of their own, and nothing is replaced.
        let out = extract(&zip, &progress).unwrap();
        assert_eq!(out, dir.join("both"));
        assert_eq!(fs::read_to_string(out.join("folder/a")).unwrap(), "A");
        assert_eq!(fs::read_to_string(out.join("@b")).unwrap(), "B");
        let one = compress(&dir, &files[..1], "one.tar.gz", &progress).unwrap();
        assert_eq!(extract(&one, &progress).unwrap(), dir.join("folder (2)"));
        fs::write(dir.join("bad.zip"), "not a zip").unwrap();
        assert!(extract(&dir.join("bad.zip"), &progress).is_err());
        assert!(!dir.join(".bad.extracting").exists());
        assert!(compress(&dir, &files, "no-ending", &progress).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }
}
