//! Small pictures of wallpapers, made on a thread of their own, so a folder of 4K pictures does
//! not freeze the window or fill the memory. A video gets its first frame from `ffmpeg` when the
//! session service has not made one (it may be an older one, or the video may have failed there).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;

use gdk_pixbuf::Pixbuf;
use nodalix_nui::ui::{ColorImage, Context, TextureHandle, TextureOptions};

/// The size of a picture in a gallery.
pub const WIDTH: i32 = 144;
pub const HEIGHT: i32 = 108;

struct Job {
    key: String,
    picture: PathBuf,
    video: Option<PathBuf>,
}

enum Slot {
    Waiting,
    Ready(TextureHandle),
    /// Nothing could be made of it.
    Broken,
}

pub struct Thumbs {
    jobs: mpsc::Sender<Job>,
    done: mpsc::Receiver<(String, Option<ColorImage>)>,
    slots: HashMap<String, Slot>,
    window: Context,
}

impl Thumbs {
    pub fn new(window: Context) -> Self {
        let (jobs, queue) = mpsc::channel::<Job>();
        let (send, done) = mpsc::channel();
        let wake = window.clone();
        // A thread that cannot start leaves the placeholders: the pictures can still be chosen.
        let _ = std::thread::Builder::new()
            .name("thumbnails".into())
            .spawn(move || {
                for job in queue {
                    let image = cover(&job.picture, WIDTH * 2, HEIGHT * 2).or_else(|| {
                        let frame = first_frame(job.video.as_deref()?)?;
                        cover(&frame, WIDTH * 2, HEIGHT * 2)
                    });
                    if send.send((job.key, image)).is_err() {
                        break;
                    }
                    wake.request_repaint();
                }
            });
        Self {
            jobs,
            done,
            slots: HashMap::new(),
            window,
        }
    }

    /// The picture of `picture`, or of the video when there is none. `None` until it is made.
    pub fn get(&mut self, picture: &Path, video: Option<&Path>) -> Option<&TextureHandle> {
        for (key, image) in self.done.try_iter() {
            let slot = match image {
                Some(image) => Slot::Ready(self.window.load_texture(
                    key.clone(),
                    image,
                    TextureOptions::LINEAR,
                )),
                None => Slot::Broken,
            };
            self.slots.insert(key, slot);
        }
        let key = format!(
            "{}|{}",
            picture.display(),
            video
                .map(Path::display)
                .map(|v| v.to_string())
                .unwrap_or_default()
        );
        if !self.slots.contains_key(&key) {
            let job = Job {
                key: key.clone(),
                picture: picture.to_path_buf(),
                video: video.map(Path::to_path_buf),
            };
            let slot = if self.jobs.send(job).is_ok() {
                Slot::Waiting
            } else {
                Slot::Broken
            };
            self.slots.insert(key.clone(), slot);
        }
        match self.slots.get(&key) {
            Some(Slot::Ready(texture)) => Some(texture),
            _ => None,
        }
    }
}

/// The picture scaled to cover `tile_w` by `tile_h` pixels, cropped from the middle.
pub fn cover(path: &Path, tile_w: i32, tile_h: i32) -> Option<ColorImage> {
    if tile_w <= 0 || tile_h <= 0 || tile_w > 4096 || tile_h > 4096 {
        return None;
    }
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    if matches!(extension.as_str(), "jpg" | "jpeg" | "png" | "webp" | "gif") {
        let mut reader = image::ImageReader::open(path)
            .ok()?
            .with_guessed_format()
            .ok()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(16384);
        limits.max_image_height = Some(16384);
        limits.max_alloc = Some(256 * 1024 * 1024);
        reader.limits(limits);
        let source = reader.decode().ok()?;
        let (w, h) = (source.width(), source.height());
        if w == 0 || h == 0 {
            return None;
        }
        let (tw, th) = (tile_w as u32, tile_h as u32);
        let (cw, ch) = crop(w, h, tw, th);
        let rgba = source
            .crop_imm((w - cw) / 2, (h - ch) / 2, cw, ch)
            .resize_exact(tw, th, image::imageops::FilterType::Triangle)
            .into_rgba8();
        return Some(ColorImage::from_rgba_unmultiplied(
            [tw as usize, th as usize],
            rgba.as_raw(),
        ));
    }
    // Keep platform loaders for SVG and JPEG XL.
    let (_, w, h) = Pixbuf::file_info(path)?;
    if w <= 0 || h <= 0 {
        return None;
    }
    let scale = f64::max(
        f64::from(tile_w) / f64::from(w),
        f64::from(tile_h) / f64::from(h),
    );
    let (cover_w, cover_h) = (
        ((f64::from(w) * scale).ceil() as i32).max(tile_w),
        ((f64::from(h) * scale).ceil() as i32).max(tile_h),
    );
    let covered = Pixbuf::from_file_at_scale(path, cover_w, cover_h, false).ok()?;
    let x = ((covered.width() - tile_w) / 2).max(0);
    let y = ((covered.height() - tile_h) / 2).max(0);
    let width = tile_w.min(covered.width()) as usize;
    let height = tile_h.min(covered.height()) as usize;
    let channels = covered.n_channels() as usize;
    let stride = covered.rowstride() as usize;
    let bytes = covered.read_pixel_bytes();
    let mut rgba = Vec::with_capacity(width * height * 4);
    for row in 0..height {
        let start = (y as usize + row) * stride + x as usize * channels;
        for pixel in bytes
            .get(start..start + width * channels)?
            .chunks_exact(channels)
        {
            rgba.extend_from_slice(pixel.get(..3)?);
            rgba.push(if covered.has_alpha() { pixel[3] } else { 255 });
        }
    }
    Some(ColorImage::from_rgba_unmultiplied([width, height], &rgba))
}

/// Crop before scaling, so a panoramic picture cannot request a very wide intermediate.
fn crop(w: u32, h: u32, tw: u32, th: u32) -> (u32, u32) {
    ((h * tw / th).clamp(1, w), (w * th / tw).clamp(1, h))
}

#[test]
fn crop_covers_landscapes_portraits_and_single_pixel_strips() {
    assert_eq!(crop(3840, 2160, 288, 216), (2880, 2160));
    assert_eq!(crop(1080, 1920, 288, 216), (1080, 810));
    assert_eq!(crop(16384, 1, 288, 216), (1, 1));
    assert_eq!(crop(1, 16384, 288, 216), (1, 1));
}

/// Where the picture of a video this app made itself is kept.
fn frame_file(video: &Path) -> Option<PathBuf> {
    use std::hash::{Hash, Hasher};
    let meta = std::fs::metadata(video).ok()?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    video.hash(&mut hasher);
    meta.len().hash(&mut hasher);
    meta.modified().ok()?.hash(&mut hasher);
    Some(
        glib::user_cache_dir()
            .join("nodalix")
            .join("settings-thumbnails")
            .join(format!("{:016x}.jpg", hasher.finish())),
    )
}

/// The first frame of a video as a small picture. `None` without `ffmpeg` or if it cannot read
/// the video.
fn first_frame(video: &Path) -> Option<PathBuf> {
    let target = frame_file(video)?;
    if target.is_file() {
        return Some(target);
    }
    std::fs::create_dir_all(target.parent()?).ok()?;
    let temporary = target.with_extension("part.jpg");
    for position in ["1", "0"] {
        let done = Command::new("ffmpeg")
            .args([
                "-nostdin",
                "-hide_banner",
                "-loglevel",
                "error",
                "-ss",
                position,
                "-i",
            ])
            .arg(video)
            .args(["-map", "0:V:0", "-frames:v", "1", "-vf"])
            .arg("scale=288:216:force_original_aspect_ratio=increase,crop=288:216")
            .args(["-q:v", "3", "-y"])
            .arg(&temporary)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if done.is_ok_and(|status| status.success())
            && std::fs::metadata(&temporary).is_ok_and(|m| m.len() > 0)
            && std::fs::rename(&temporary, &target).is_ok()
        {
            return Some(target);
        }
    }
    let _ = std::fs::remove_file(&temporary);
    None
}
