//! Cutting a piece out of a video: which piece is allowed, how it is shown, and the command that
//! cuts it. By default the piece is copied, not encoded again, so it is fast and loses nothing;
//! the price is that it can only begin on a key frame, and the player says so. An exact cut begins
//! where asked, by encoding the video again.

use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The shortest piece worth keeping, in seconds.
pub const SHORTEST: f64 = 0.1;

/// A piece of a video, in seconds from its start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    pub start: f64,
    pub end: f64,
}

impl Cut {
    /// The piece from `start` to `end` of a video `duration` long, or `None` if it is not a piece
    /// of it (not numbers, backwards, outside it, or shorter than [`SHORTEST`]).
    pub fn new(start: f64, end: f64, duration: f64) -> Option<Self> {
        let sane = start.is_finite() && end.is_finite() && duration.is_finite();
        (sane && start >= 0.0 && end <= duration + 0.001 && end - start >= SHORTEST).then_some(
            Self {
                start,
                end: end.min(duration),
            },
        )
    }

    pub fn length(&self) -> f64 {
        self.end - self.start
    }

    /// Whether this is the whole video, so that there is nothing to cut.
    pub fn is_all_of(&self, duration: f64) -> bool {
        self.start <= 0.001 && self.end >= duration - 0.001
    }
}

/// How the piece is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// The video as it is: quick and lossless, beginning on a key frame.
    Copy,
    /// The video encoded again: slower, beginning exactly where asked.
    Exact,
}

/// What to encode an exact cut with, for the kind of file it goes into: the video codec and its
/// quality, and the sound codec and its rate. Only the first video stream is encoded, so that a
/// cover picture stays as it is.
fn encoders(output: &Path) -> &'static [&'static str] {
    let ext = output
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase());
    match ext.as_deref() {
        Some("webm") => &[
            "-c:v:0",
            "libvpx-vp9",
            "-crf:v:0",
            "30",
            "-b:v:0",
            "0",
            "-c:a",
            "libopus",
            "-b:a",
            "160k",
        ],
        Some("ogv" | "ogg") => &[
            "-c:v:0",
            "libtheora",
            "-q:v:0",
            "7",
            "-c:a",
            "libvorbis",
            "-q:a",
            "5",
        ],
        _ => &[
            "-c:v:0", "libx264", "-crf:v:0", "18", "-preset", "medium", "-c:a", "aac", "-b:a",
            "192k",
        ],
    }
}

/// A time for people: `0:07.4`, `12:03.0`, `1:02:03.0`.
pub fn clock(seconds: f64) -> String {
    let tenths = if seconds.is_finite() && seconds > 0.0 {
        (seconds * 10.0).round() as u64
    } else {
        0
    };
    let (whole, tenth) = (tenths / 10, tenths % 10);
    let (hours, minutes, secs) = (whole / 3600, whole / 60 % 60, whole % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{secs:02}.{tenth}")
    } else {
        format!("{minutes}:{secs:02}.{tenth}")
    }
}

/// The arguments for `ffmpeg` that write `cut` of `input` into `output`, with every stream and
/// the file's tags kept. `-nostdin` so that it never waits for a key; `-y` because the person has
/// already been asked about replacing the file.
pub fn ffmpeg_args(input: &Path, output: &Path, cut: &Cut, method: Method) -> Vec<OsString> {
    let mut args: Vec<OsString> = ["-nostdin", "-y", "-loglevel", "error", "-ss"]
        .iter()
        .map(OsString::from)
        .collect();
    args.push(format!("{:.3}", cut.start).into());
    args.push("-i".into());
    args.push(input.into());
    args.push("-t".into());
    args.push(format!("{:.3}", cut.length()).into());
    // Everything is copied, and then the video and sound of an exact cut are encoded instead.
    let encoded = match method {
        Method::Copy => &[][..],
        Method::Exact => encoders(output),
    };
    let keep = ["-map_metadata", "0", "-avoid_negative_ts", "make_zero"];
    for word in ["-map", "0", "-c", "copy"]
        .iter()
        .chain(encoded)
        .chain(&keep)
    {
        args.push(word.into());
    }
    args.push(output.into());
    args
}

/// The name offered for the cut: `holiday.mp4` becomes `holiday (trimmed).mp4`.
pub fn suggested_name(input: &Path) -> String {
    let stem = input
        .file_stem()
        .map_or_else(|| "video".to_string(), |s| s.to_string_lossy().into_owned());
    match input.extension() {
        Some(ext) => format!("{stem} (trimmed).{}", ext.to_string_lossy()),
        None => format!("{stem} (trimmed)"),
    }
}

/// The last line `ffmpeg` said, for telling what went wrong.
pub fn last_complaint(stderr: &str) -> String {
    stderr
        .lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty())
        .unwrap_or("ffmpeg stopped without saying why")
        .chars()
        .take(300)
        .collect()
}

/// Whether a program of that name is in the folders of `path` (the value of `PATH`).
pub fn on_path(name: &str, path: &std::ffi::OsStr) -> bool {
    std::env::split_paths(path).any(|dir| dir.join(name).is_file())
}

/// Whether `ffmpeg` can be run, so that the player knows to offer cutting at all.
pub fn ffmpeg_installed() -> bool {
    std::env::var_os("PATH").is_some_and(|path| on_path("ffmpeg", &path))
}

/// Why a cut was not made.
#[derive(Debug, PartialEq, Eq)]
pub enum TrimError {
    /// `ffmpeg` is not installed.
    NoFfmpeg,
    /// The copy would be written over the video it is cut from.
    SameFile,
    /// `ffmpeg` ran and failed, or the file could not be put in place; the reason as it was told.
    Failed(String),
}

impl fmt::Display for TrimError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoFfmpeg => f.write_str("ffmpeg is not installed"),
            Self::SameFile => f.write_str("the copy would replace the original"),
            Self::Failed(why) => f.write_str(why),
        }
    }
}

/// Where the cut is written before it takes the place of `dest`: beside it, with the same
/// extension, because `ffmpeg` picks the container from the name.
fn temp_beside(dest: &Path) -> PathBuf {
    let stem = dest
        .file_stem()
        .map_or_else(|| "video".to_string(), |s| s.to_string_lossy().into_owned());
    let ext = dest
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    dest.with_file_name(format!(".{stem}.vista-{}{ext}", std::process::id()))
}

/// Writes `cut` of `input` into `output` with `ffmpeg`. Nothing is left at `output` unless the
/// whole cut was made, and a file already there is replaced only then.
pub fn run(input: &Path, output: &Path, cut: &Cut, method: Method) -> Result<(), TrimError> {
    let same = match (fs::canonicalize(input), fs::canonicalize(output)) {
        (Ok(a), Ok(b)) => a == b,
        _ => input == output,
    };
    if same {
        return Err(TrimError::SameFile);
    }
    let temp = temp_beside(output);
    let done = Command::new("ffmpeg")
        .args(ffmpeg_args(input, &temp, cut, method))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .output();
    let result = match done {
        Err(e) if e.kind() == ErrorKind::NotFound => Err(TrimError::NoFfmpeg),
        Err(e) => Err(TrimError::Failed(e.to_string())),
        Ok(out) if !out.status.success() => Err(TrimError::Failed(last_complaint(
            &String::from_utf8_lossy(&out.stderr),
        ))),
        Ok(_) => fs::rename(&temp, output).map_err(|e| TrimError::Failed(e.to_string())),
    };
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cut_has_to_be_a_piece_of_the_video() {
        assert!(Cut::new(1.0, 5.0, 10.0).is_some());
        assert!(Cut::new(0.0, 10.0, 10.0).is_some());
        assert_eq!(Cut::new(5.0, 5.0, 10.0), None);
        assert_eq!(Cut::new(6.0, 5.0, 10.0), None);
        assert_eq!(Cut::new(-1.0, 5.0, 10.0), None);
        assert_eq!(Cut::new(1.0, 12.0, 10.0), None);
        assert_eq!(Cut::new(1.0, 1.05, 10.0), None);
        assert_eq!(Cut::new(f64::NAN, 5.0, 10.0), None);
        assert_eq!(Cut::new(0.0, f64::INFINITY, f64::INFINITY), None);
    }

    #[test]
    fn the_end_is_never_past_the_video() {
        let cut = Cut::new(1.0, 10.0005, 10.0).expect("a piece");
        assert!((cut.end - 10.0).abs() < 1e-9);
        assert!((cut.length() - 9.0).abs() < 1e-9);
    }

    #[test]
    fn the_whole_video_is_not_a_cut_worth_making() {
        assert!(Cut::new(0.0, 10.0, 10.0).expect("a piece").is_all_of(10.0));
        assert!(!Cut::new(0.5, 10.0, 10.0).expect("a piece").is_all_of(10.0));
        assert!(!Cut::new(0.0, 9.0, 10.0).expect("a piece").is_all_of(10.0));
    }

    #[test]
    fn times_read_as_a_clock() {
        assert_eq!(clock(0.0), "0:00.0");
        assert_eq!(clock(7.44), "0:07.4");
        assert_eq!(clock(59.96), "1:00.0");
        assert_eq!(clock(723.0), "12:03.0");
        assert_eq!(clock(3723.0), "1:02:03.0");
        assert_eq!(clock(-4.0), "0:00.0");
        assert_eq!(clock(f64::NAN), "0:00.0");
    }

    #[test]
    fn the_command_copies_the_piece_and_keeps_everything() {
        let cut = Cut::new(2.5, 9.0, 20.0).expect("a piece");
        let args = ffmpeg_args(
            Path::new("/v/in.mp4"),
            Path::new("/v/out.mp4"),
            &cut,
            Method::Copy,
        );
        let text: Vec<String> = args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let at = |w: &str| text.iter().position(|a| a == w).expect("present");
        assert_eq!(text[at("-ss") + 1], "2.500");
        assert_eq!(text[at("-t") + 1], "6.500");
        assert_eq!(text[at("-i") + 1], "/v/in.mp4");
        assert_eq!(text[at("-c") + 1], "copy");
        assert_eq!(text[at("-map") + 1], "0");
        assert_eq!(text.last().map(String::as_str), Some("/v/out.mp4"));
        // The start comes before the input, so that it is a seek and not a decode.
        assert!(at("-ss") < at("-i"));
        assert!(text.contains(&"-nostdin".to_string()));
    }

    fn words(cut: &Cut, output: &str, method: Method) -> String {
        ffmpeg_args(Path::new("in.mp4"), Path::new(output), cut, method)
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn an_exact_cut_encodes_the_picture_and_the_sound_again() {
        let cut = Cut::new(2.5, 9.0, 20.0).expect("a piece");
        let mp4 = words(&cut, "out.mp4", Method::Exact);
        assert!(mp4.contains("-c copy -c:v:0 libx264"), "{mp4}");
        assert!(mp4.contains("-c:a aac"), "{mp4}");
        let webm = words(&cut, "out.WebM", Method::Exact);
        assert!(webm.contains("-c:v:0 libvpx-vp9"), "{webm}");
        assert!(webm.contains("-c:a libopus"), "{webm}");
        let ogv = words(&cut, "out.ogv", Method::Exact);
        assert!(ogv.contains("-c:v:0 libtheora"), "{ogv}");
        assert!(ogv.contains("-c:a libvorbis"), "{ogv}");
        assert!(!words(&cut, "out.mp4", Method::Copy).contains("libx264"));
    }

    #[test]
    fn an_exact_cut_is_as_long_as_asked_wherever_the_key_frames_are() {
        if !ffmpeg_present() {
            return;
        }
        let dir = folder("exact");
        let (input, output) = (dir.join("in.mkv"), dir.join("out.mkv"));
        // One key frame only, at the very start.
        make_video(&input, "300");
        let cut = Cut::new(1.0, 2.0, 3.0).expect("a piece");
        run(&input, &output, &cut, Method::Exact).expect("the cut is made");
        let length = length_of(&output);
        assert!((0.8..=1.2).contains(&length), "{length}");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_name_starting_with_a_dash_is_still_a_file() {
        let cut = Cut::new(0.0, 1.0, 2.0).expect("a piece");
        let args = ffmpeg_args(
            Path::new("-in.mp4"),
            Path::new("out.mp4"),
            &cut,
            Method::Copy,
        );
        let at = args.iter().position(|a| a == "-i").expect("present");
        assert_eq!(args[at + 1], OsString::from("-in.mp4"));
    }

    #[test]
    fn the_suggested_name_keeps_the_extension() {
        assert_eq!(
            suggested_name(Path::new("/a/holiday.mp4")),
            "holiday (trimmed).mp4"
        );
        assert_eq!(suggested_name(Path::new("clip")), "clip (trimmed)");
        assert_eq!(
            suggested_name(Path::new("/a/b.tar.mkv")),
            "b.tar (trimmed).mkv"
        );
    }

    #[test]
    fn the_last_complaint_is_the_last_line_said() {
        assert_eq!(last_complaint("a\n\nboom\n \n"), "boom");
        assert_eq!(last_complaint(""), "ffmpeg stopped without saying why");
        assert_eq!(last_complaint(&"x".repeat(1000)).len(), 300);
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vista-trim-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("a folder");
        dir
    }

    /// `00:00:01.50` as 1.5.
    fn seconds_of(clock: &str) -> Option<f64> {
        let mut parts = clock.split(':');
        let (h, m, s) = (parts.next()?, parts.next()?, parts.next()?);
        Some(
            h.parse::<f64>().ok()? * 3600.0
                + m.parse::<f64>().ok()? * 60.0
                + s.parse::<f64>().ok()?,
        )
    }

    #[test]
    fn a_program_is_found_only_in_the_folders_given() {
        let (with, without) = (folder("on-path-with"), folder("on-path-without"));
        fs::write(with.join("ffmpeg"), b"").expect("written");
        let path = std::env::join_paths([&without, &with]).expect("joined");
        assert!(on_path("ffmpeg", &path));
        assert!(!on_path("ffmpeg", without.as_os_str()));
        assert!(!on_path("ffmpeg", std::ffi::OsStr::new("")));
        let _ = fs::remove_dir_all(with);
        let _ = fs::remove_dir_all(without);
    }

    fn ffmpeg_present() -> bool {
        Command::new("ffmpeg")
            .arg("-version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok()
    }

    /// Three seconds of a test picture, with a key frame every `gop` frames of ten a second.
    fn make_video(at: &Path, gop: &str) {
        let made = Command::new("ffmpeg")
            .args(["-nostdin", "-y", "-loglevel", "error", "-f", "lavfi", "-i"])
            .arg("testsrc=duration=3:size=64x48:rate=10")
            .args(["-g", gop, "-c:v", "mpeg4"])
            .arg(at)
            .status()
            .expect("ffmpeg runs");
        assert!(made.success(), "the test video could not be made");
    }

    fn length_of(video: &Path) -> f64 {
        let probe = Command::new("ffmpeg")
            .args(["-nostdin", "-i"])
            .arg(video)
            .args(["-f", "null", "-"])
            .output()
            .expect("ffmpeg runs");
        let said = String::from_utf8_lossy(&probe.stderr).into_owned();
        assert!(probe.status.success(), "{said}");
        said.rsplit("time=")
            .next()
            .and_then(|t| t.get(..11))
            .and_then(seconds_of)
            .expect("a time was printed")
    }

    #[test]
    fn the_original_is_never_the_destination() {
        let dir = folder("same");
        let video = dir.join("a.mp4");
        fs::write(&video, b"not really a video").expect("written");
        let cut = Cut::new(0.0, 1.0, 2.0).expect("a piece");
        assert_eq!(
            run(&video, &video, &cut, Method::Copy),
            Err(TrimError::SameFile)
        );
        // The same file by another way of writing its name.
        let roundabout = dir.join(".").join("a.mp4");
        assert_eq!(
            run(&video, &roundabout, &cut, Method::Copy),
            Err(TrimError::SameFile)
        );
        assert_eq!(
            fs::read(&video).expect("still there"),
            b"not really a video"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_cut_is_made_or_ffmpeg_is_reported_missing() {
        let dir = folder("cut");
        let (input, output) = (dir.join("in.mkv"), dir.join("out.mkv"));
        let cut = Cut::new(1.0, 2.0, 3.0).expect("a piece");
        if !ffmpeg_present() {
            // Where there is no ffmpeg the failure has to be that, and leave nothing behind.
            fs::write(&input, b"x").expect("written");
            assert_eq!(
                run(&input, &output, &cut, Method::Copy),
                Err(TrimError::NoFfmpeg)
            );
            assert!(!output.exists());
            assert_eq!(fs::read_dir(&dir).expect("listed").count(), 1);
            let _ = fs::remove_dir_all(dir);
            return;
        }
        make_video(&input, "5");
        run(&input, &output, &cut, Method::Copy).expect("the cut is made");
        // About one second, give or take the key frame the cut had to begin on.
        let length = length_of(&output);
        assert!((0.5..=2.0).contains(&length), "{length}");
        // Nothing but the two videos is left in the folder.
        assert_eq!(fs::read_dir(&dir).expect("listed").count(), 2);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_failed_cut_leaves_nothing_and_says_why() {
        if !ffmpeg_present() {
            return;
        }
        let dir = folder("fail");
        let (input, output) = (dir.join("junk.mp4"), dir.join("out.mp4"));
        fs::write(&input, b"this is not a video").expect("written");
        let cut = Cut::new(0.0, 1.0, 2.0).expect("a piece");
        assert!(matches!(
            run(&input, &output, &cut, Method::Copy),
            Err(TrimError::Failed(_))
        ));
        assert!(!output.exists());
        assert_eq!(fs::read_dir(&dir).expect("listed").count(), 1);
        let _ = fs::remove_dir_all(dir);
    }
}
