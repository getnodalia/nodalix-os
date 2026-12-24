//! The pictures notes show: decoded away from the window, kept while the note is open.

use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use nodalix_nui::ui::{self, ColorImage, TextureHandle, TextureOptions};

/// The longest side a picture is kept at; larger ones are made smaller as they are read.
const SIDE: u32 = 1600;
/// A file larger than this is not read.
const BYTES: u64 = 40 * 1024 * 1024;
/// What decoding one picture may take.
const MEMORY: u64 = 256 * 1024 * 1024;

enum State {
    Loading,
    Ready(TextureHandle),
    Failed,
}

pub struct Pictures {
    known: HashMap<PathBuf, State>,
    send: mpsc::Sender<(PathBuf, Option<ColorImage>)>,
    receive: mpsc::Receiver<(PathBuf, Option<ColorImage>)>,
    /// Counts what has arrived, so that the text is laid out again when something has.
    pub revision: u64,
}

impl Default for Pictures {
    fn default() -> Self {
        let (send, receive) = mpsc::channel();
        Self {
            known: HashMap::new(),
            send,
            receive,
            revision: 0,
        }
    }
}

fn decode(path: &Path) -> Option<ColorImage> {
    if std::fs::metadata(path).ok()?.len() > BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MEMORY);
    reader.limits(limits);
    let mut picture = reader.decode().ok()?;
    if picture.width() > SIDE || picture.height() > SIDE {
        picture = picture.thumbnail(SIDE, SIDE);
    }
    let rgba = picture.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}

impl Pictures {
    /// Takes what has been read since the last frame.
    pub fn receive(&mut self, ctx: &ui::Context) {
        while let Ok((path, image)) = self.receive.try_recv() {
            let state = match image {
                Some(image) => State::Ready(ctx.load_texture(
                    path.to_string_lossy(),
                    image,
                    TextureOptions::LINEAR,
                )),
                None => State::Failed,
            };
            self.known.insert(path, state);
            self.revision += 1;
        }
    }

    /// The picture at `path`, asking for it if it is new. `Err(true)` while it is being read,
    /// `Err(false)` when it cannot be shown.
    pub fn get(&mut self, ctx: &ui::Context, path: &Path) -> Result<&TextureHandle, bool> {
        if !self.known.contains_key(path) {
            let send = self.send.clone();
            let ctx = ctx.clone();
            let file = path.to_path_buf();
            let spawned = std::thread::Builder::new()
                .name("picture".into())
                .spawn(move || {
                    let image = decode(&file);
                    if send.send((file, image)).is_ok() {
                        ctx.request_repaint();
                    }
                });
            let state = if spawned.is_ok() {
                State::Loading
            } else {
                State::Failed
            };
            self.known.insert(path.to_path_buf(), state);
        }
        match self.known.get(path) {
            Some(State::Ready(texture)) => Ok(texture),
            Some(State::Loading) => Err(true),
            _ => Err(false),
        }
    }

    /// Lets go of every picture: another note is shown.
    pub fn clear(&mut self) {
        self.known.clear();
    }
}

/// A pasted picture as the bytes of a PNG file.
pub fn png(image: &ColorImage) -> Result<Vec<u8>, image::ImageError> {
    let [width, height] = image.size;
    let pixels: Vec<u8> = image
        .pixels
        .iter()
        .flat_map(|p| p.to_srgba_unmultiplied())
        .collect();
    let size = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let mut out = Cursor::new(Vec::new());
    image::write_buffer_with_format(
        &mut out,
        &pixels,
        size(width),
        size(height),
        image::ExtendedColorType::Rgba8,
        image::ImageFormat::Png,
    )?;
    Ok(out.into_inner())
}
