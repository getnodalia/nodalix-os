//! Where a screenshot is kept and what it is called. The picture itself is taken by the desktop
//! (through the screenshot portal); this is what happens to the file afterwards.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The seconds the user can ask to wait before the shot.
pub const DELAYS: [u32; 4] = [0, 3, 5, 10];
/// The longest wait the command line accepts.
pub const MAX_DELAY: u32 = 60;

/// A moment, as the calendar and the clock show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moment {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

/// `Screenshot from 2026-12-19 01-30-05.png`, or its Spanish form. No colons, so that the name is
/// fine on every file system.
pub fn file_name(at: Moment, spanish: bool) -> String {
    let stamp = format!(
        "{:04}-{:02}-{:02} {:02}-{:02}-{:02}",
        at.year, at.month, at.day, at.hour, at.minute, at.second
    );
    if spanish {
        format!("Captura de pantalla del {stamp}.png")
    } else {
        format!("Screenshot from {stamp}.png")
    }
}

/// Where screenshots are kept: `Screenshots` inside the Pictures folder (the user's own choice of
/// it, or `~/Pictures`).
pub fn folder(pictures: Option<&Path>, home: Option<&Path>) -> Option<PathBuf> {
    let pictures = match pictures {
        Some(p) => p.to_path_buf(),
        None => home?.join("Pictures"),
    };
    Some(pictures.join("Screenshots"))
}

/// `name` if nothing in `dir` has it, otherwise `name (2)`, `name (3)`… before the extension.
pub fn unique(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(dot) if dot > 0 => (&name[..dot], &name[dot..]),
        _ => (name, ""),
    };
    (2..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

/// Brings the file the portal made into `dir` under `name`. A file that is already in `dir` stays
/// where it is (and keeps the name the desktop gave it). Otherwise it is moved, or copied and the
/// original removed when the two places are on different file systems.
pub fn keep(from: &Path, dir: &Path, name: &str) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    if from.parent() == Some(dir) {
        return Ok(from.to_path_buf());
    }
    let to = unique(dir, name);
    if fs::rename(from, &to).is_err() {
        fs::copy(from, &to)?;
        fs::remove_file(from)?;
    }
    Ok(to)
}

/// The delay in `--delay=N` or `--delay N`, kept within [`MAX_DELAY`].
pub fn parse_delay(text: &str) -> Option<u32> {
    text.trim().parse::<u32>().ok().map(|n| n.min(MAX_DELAY))
}

/// What the command line asked for.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Request {
    /// Take the shot right away, without showing the window first.
    pub mode: Option<Mode>,
    pub delay: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The whole screen, without asking.
    Screen,
    /// The desktop's own picker: an area, a window or the screen.
    Interactive,
}

pub fn parse_args(args: impl Iterator<Item = String>) -> Request {
    let mut request = Request::default();
    let mut args = args.peekable();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--screen" | "-s" => request.mode = Some(Mode::Screen),
            "--area" | "--interactive" | "-i" | "-a" => request.mode = Some(Mode::Interactive),
            "--delay" | "-d" => {
                if let Some(n) = args.next().as_deref().and_then(parse_delay) {
                    request.delay = n;
                }
            }
            other => {
                if let Some(n) = other.strip_prefix("--delay=").and_then(parse_delay) {
                    request.delay = n;
                }
            }
        }
    }
    request
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("capturas-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    const AT: Moment = Moment {
        year: 2026,
        month: 12,
        day: 9,
        hour: 1,
        minute: 5,
        second: 7,
    };

    #[test]
    fn names_have_no_colons_and_are_padded() {
        assert_eq!(
            file_name(AT, false),
            "Screenshot from 2026-12-09 01-05-07.png"
        );
        assert_eq!(
            file_name(AT, true),
            "Captura de pantalla del 2026-12-09 01-05-07.png"
        );
    }

    #[test]
    fn the_folder_follows_the_pictures_folder() {
        assert_eq!(
            folder(
                Some(Path::new("/data/Imágenes")),
                Some(Path::new("/home/a"))
            ),
            Some(PathBuf::from("/data/Imágenes/Screenshots"))
        );
        assert_eq!(
            folder(None, Some(Path::new("/home/a"))),
            Some(PathBuf::from("/home/a/Pictures/Screenshots"))
        );
        assert_eq!(folder(None, None), None);
    }

    #[test]
    fn a_taken_name_gets_a_number_before_the_extension() {
        let d = dir("unique");
        assert_eq!(unique(&d, "a.png"), d.join("a.png"));
        fs::write(d.join("a.png"), b"x").unwrap();
        assert_eq!(unique(&d, "a.png"), d.join("a (2).png"));
        fs::write(d.join("a (2).png"), b"x").unwrap();
        assert_eq!(unique(&d, "a.png"), d.join("a (3).png"));
        fs::write(d.join("plain"), b"x").unwrap();
        assert_eq!(unique(&d, "plain"), d.join("plain (2)"));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_file_is_moved_into_the_folder_and_never_overwrites() {
        let d = dir("keep");
        let from = d.join("tmp-shot.png");
        fs::write(&from, b"new").unwrap();
        let shots = d.join("Pictures/Screenshots");
        fs::create_dir_all(&shots).unwrap();
        fs::write(shots.join("a.png"), b"old").unwrap();
        let kept = keep(&from, &shots, "a.png").unwrap();
        assert_eq!(kept, shots.join("a (2).png"));
        assert_eq!(fs::read(&kept).unwrap(), b"new");
        assert_eq!(fs::read(shots.join("a.png")).unwrap(), b"old");
        assert!(!from.exists());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_file_already_in_the_folder_stays() {
        let d = dir("stay");
        let from = d.join("desktop-name.png");
        fs::write(&from, b"x").unwrap();
        assert_eq!(keep(&from, &d, "other.png").unwrap(), from);
        assert!(from.exists());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_missing_file_is_an_error_not_a_panic() {
        let d = dir("missing");
        assert!(keep(&d.join("nope.png"), &d.join("out"), "a.png").is_err());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn the_command_line() {
        let parse = |a: &[&str]| parse_args(a.iter().map(|s| s.to_string()));
        assert_eq!(parse(&[]), Request::default());
        assert_eq!(
            parse(&["--screen", "--delay=5"]),
            Request {
                mode: Some(Mode::Screen),
                delay: 5
            }
        );
        assert_eq!(
            parse(&["-i", "-d", "3"]),
            Request {
                mode: Some(Mode::Interactive),
                delay: 3
            }
        );
        // Too long a wait is cut, and nonsense is ignored.
        assert_eq!(parse(&["--delay=9999"]).delay, MAX_DELAY);
        assert_eq!(parse(&["--delay=abc", "--bogus"]).delay, 0);
    }
}
