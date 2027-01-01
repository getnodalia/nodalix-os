// SPDX-License-Identifier: GPL-3.0-or-later
//! Native, muted playback. Keep the poster for blur, lock and decode failure.
use super::{Picture, Update, setting};
use smithay::{
    backend::{allocator::Fourcc, renderer::element::memory::MemoryRenderBuffer},
    reexports::calloop::channel::SyncSender,
    utils::{Rectangle, Transform},
};
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::TrySendError,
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

/// Keep the source cadence (including fractional NTSC rates) up to 60 Hz.
/// Upsampling 24 Hz footage would only send duplicate full-screen buffers.
fn filter((w, h): (u32, u32)) -> String {
    format!(
        "fps=fps='if(gt(source_fps,0),min(source_fps,60),30)',scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h},setsar=1"
    )
}

/// The decoder owns the buffer until all its pixels are ready. In particular
/// the render thread never waits for a pipe read or copies a full RGBA image.
fn read_frame(
    stream: &mut impl Read,
    (w, h): (u32, u32),
    spare: Option<Picture>,
) -> std::io::Result<Picture> {
    let size = (f64::from(w), f64::from(h));
    let pixels = (w as i32, h as i32);
    let whole = Rectangle::from_size(pixels.into());
    let mut picture = spare.filter(|p| p.size == size).unwrap_or_else(|| Picture {
        size,
        buffer: MemoryRenderBuffer::new(
            Fourcc::Abgr8888,
            pixels,
            1,
            Transform::Normal,
            Some(vec![whole]),
        ),
    });
    picture.buffer.render().draw(|bytes| {
        stream.read_exact(bytes)?;
        Ok::<_, std::io::Error>(vec![whole])
    })?;
    Ok(picture)
}

/// One slot per decoder, with one event outstanding. Replace an unconsumed
/// frame instead of letting stale frames accumulate behind input events.
#[derive(Default)]
pub(super) struct Frames {
    next: Mutex<Option<Picture>>,
    recycled: Mutex<Option<Picture>>,
}

impl Frames {
    fn publish(
        self: &Arc<Self>,
        picture: Picture,
        ready: &SyncSender<Update>,
    ) -> Result<Option<Picture>, ()> {
        if let Some(old) = self.next.lock().unwrap().replace(picture) {
            return Ok(Some(old));
        }
        match ready.try_send(Update::Frame(self.clone())) {
            Ok(()) => Ok(None),
            // The poster has priority when switching wallpaper.
            Err(TrySendError::Full(_)) => Ok(self.next.lock().unwrap().take()),
            Err(TrySendError::Disconnected(_)) => Err(()),
        }
    }

    pub(super) fn present(&self, destination: Option<&mut Picture>) -> bool {
        let Some(mut picture) = self.next.lock().unwrap().take() else {
            return false;
        };
        let draw = destination.is_some();
        if let Some(current) = destination {
            std::mem::swap(current, &mut picture);
        }
        *self.recycled.lock().unwrap() = Some(picture);
        draw
    }
}

fn decoder(path: &Path, size: (u32, u32)) -> std::io::Result<Child> {
    let filter = filter(size);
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
                let frames = Arc::new(Frames::default());
                let mut spare = None;
                while !stopping.load(Ordering::Relaxed) {
                    if paused.load(Ordering::Relaxed) {
                        thread::sleep(Duration::from_millis(100));
                        continue;
                    }
                    let reusable = spare
                        .take()
                        .or_else(|| frames.recycled.lock().unwrap().take());
                    let Ok(image) = read_frame(&mut stream, (w, h), reusable) else {
                        break;
                    };
                    let Ok(old) = frames.publish(image, &ready) else {
                        break;
                    };
                    spare = old;
                }
            })?,
    );
    Ok(player)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn sample(value: u8) -> Picture {
        read_frame(&mut &[value; 16][..], (2, 2), None).unwrap()
    }

    #[test]
    fn only_a_complete_frame_can_replace_the_current_picture() {
        let result = read_frame(&mut &[7; 15][..], (2, 2), Some(sample(1)));
        assert!(matches!(result, Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof));
        let next = read_frame(&mut &[9; 32][..], (4, 2), Some(sample(1))).unwrap();
        assert_eq!(next.size, (4.0, 2.0));
    }

    #[test]
    fn delayed_compositor_takes_the_latest_frame_and_recycles_the_previous_one() {
        let (ready, _receiver) = smithay::reexports::calloop::channel::sync_channel(1);
        let frames = Arc::new(Frames::default());
        let mut current = sample(0);
        assert!(frames.publish(sample(1), &ready).unwrap().is_none());
        let spare = frames.publish(sample(2), &ready).unwrap();
        assert!(spare.is_some());
        assert!(frames.present(Some(&mut current)));
        assert!(!frames.present(Some(&mut current)));
        assert!(frames.recycled.lock().unwrap().is_some());
        current
            .buffer
            .render()
            .draw(|bytes| {
                assert_eq!(bytes, &[2; 16]);
                Ok::<_, ()>(Vec::new())
            })
            .unwrap();
    }

    #[test]
    fn a_queued_poster_cannot_be_overtaken_by_video() {
        let (ready, _receiver) = smithay::reexports::calloop::channel::sync_channel(1);
        assert!(ready.try_send(Update::Poster(None)).is_ok());
        let frames = Arc::new(Frames::default());
        assert!(frames.publish(sample(1), &ready).unwrap().is_some());
        assert!(!frames.present(Some(&mut sample(0))));
    }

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
