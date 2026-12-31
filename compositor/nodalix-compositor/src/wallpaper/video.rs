// SPDX-License-Identifier: GPL-3.0-or-later
//! Native, muted playback. Keep the poster for blur, lock and decode failure.
use super::{Update, setting};
use image::RgbaImage;
use smithay::reexports::calloop::channel::SyncSender;
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

const HANABI: &str = "io.github.jeffshee.hanabi-extension";

fn format(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "mp4" => Some("mov"),
        "webm" | "mkv" => Some("matroska"),
        _ => None,
    }
}

fn approved(path: &Path, roots: &[PathBuf]) -> Option<PathBuf> {
    let file = path.canonicalize().ok()?;
    format(&file)?;
    (file.is_file()
        && roots
            .iter()
            .any(|root| file.parent() == Some(root.as_path())))
    .then_some(file)
}

pub fn selected() -> Option<PathBuf> {
    if std::env::var_os("NODALIX_WALLPAPER").is_some()
        || std::env::var("NODALIX_ANIMATIONS").as_deref() == Ok("0")
        || !setting("org.gnome.shell", "enabled-extensions")?
            .contains("'hanabi-extension@jeffshee.github.io'")
        || setting("os.nodalix.shell.effects", "low-power").as_deref() == Some("true")
        || setting("org.gnome.desktop.interface", "enable-animations").as_deref() == Some("false")
    {
        return None;
    }
    let path = setting(HANABI, "video-path")?;
    let mut roots = vec![PathBuf::from("/usr/share/backgrounds/nodalix/animated")];
    if let Some(data) = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
    {
        roots.push(data.join("backgrounds/nodalix/animated"));
    }
    approved(Path::new(&path), &roots)
}

fn dimensions((w, h): (u32, u32)) -> (u32, u32) {
    let scale = (1920.0 / f64::from(w.max(h).max(1))).min(1.0);
    let even = |v| ((f64::from(v) * scale).round() as u32 & !1).max(2);
    (even(w), even(h))
}

pub struct Player {
    child: Child,
    stopping: Arc<AtomicBool>,
    reader: Option<thread::JoinHandle<()>>,
}
impl Drop for Player {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Relaxed);
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

fn decoder(path: &Path, (w, h): (u32, u32)) -> std::io::Result<Child> {
    let filter =
        format!("fps=24,scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h},setsar=1");
    Command::new("setpriv")
        .args([
            "--pdeathsig",
            "TERM",
            "--",
            "ffmpeg",
            "-nostdin",
            "-loglevel",
            "error",
            "-protocol_whitelist",
            "file",
            "-stream_loop",
            "-1",
            "-re",
            "-threads",
            "2",
            "-f",
            format(path).unwrap_or("mov"),
            "-i",
        ])
        .arg(path)
        .args([
            "-map",
            "0:V:0",
            "-an",
            "-sn",
            "-dn",
            "-filter_threads",
            "1",
            "-vf",
            &filter,
            "-threads",
            "1",
            "-pix_fmt",
            "rgba",
            "-f",
            "rawvideo",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
}

pub fn play(
    path: &Path,
    size: (u32, u32),
    ready: SyncSender<Update>,
    paused: Arc<AtomicBool>,
) -> std::io::Result<Player> {
    let (w, h) = dimensions(size);
    let mut child = decoder(path, (w, h))?;
    let mut stream = child.stdout.take().expect("piped ffmpeg output");
    let stopping = Arc::new(AtomicBool::new(false));
    let mut player = Player {
        child,
        stopping: stopping.clone(),
        reader: None,
    };
    player.reader = Some(
        thread::Builder::new()
            .name("wallpaper-video".into())
            .spawn(move || {
                while !stopping.load(Ordering::Relaxed) {
                    if paused.load(Ordering::Relaxed) {
                        thread::sleep(Duration::from_millis(100));
                        continue;
                    }
                    let mut image = RgbaImage::new(w, h);
                    if stream.read_exact(image.as_mut()).is_err() {
                        break;
                    }
                    // One outstanding frame at most, never queue seconds of stale images.
                    if let Err(std::sync::mpsc::TrySendError::Disconnected(_)) =
                        ready.try_send(Update::Frame(image))
                    {
                        break;
                    }
                }
            })?,
    );
    Ok(player)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_landscape_portrait_and_odd_sizes() {
        assert_eq!(dimensions((3840, 2160)), (1920, 1080));
        assert_eq!(dimensions((2160, 3840)), (1080, 1920));
        assert_eq!(dimensions((1279, 719)), (1278, 718));
        assert_eq!(dimensions((0, 0)), (2, 2));
    }
    #[test]
    fn never_open_playlists_or_links_outside_the_collection() {
        let dir = std::env::temp_dir().join(format!("nodalix-video-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let root = dir.join("collection");
        std::fs::create_dir(&root).unwrap();
        let roots = std::slice::from_ref(&root);
        for name in ["movie.mp4", "local.webm", "list.m3u8"] {
            let path = root.join(name);
            std::fs::write(&path, []).unwrap();
            assert_eq!(approved(&path, roots).is_some(), !name.ends_with("m3u8"));
        }
        let outside = dir.join("other.mp4");
        std::fs::write(&outside, []).unwrap();
        std::os::unix::fs::symlink(outside, root.join("link.mp4")).unwrap();
        assert_eq!(approved(&root.join("link.mp4"), roots), None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
