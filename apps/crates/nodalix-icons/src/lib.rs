//! The icons of the desktop's icon theme as textures for Nodalia UI. They are found and decoded
//! on a thread of their own, once each, so a list of applications never waits for them.

mod theme;

use std::collections::HashMap;
use std::sync::mpsc;

use egui::{pos2, Color32, ColorImage, Context, Rect, TextureHandle, TextureOptions, Ui};

pub use theme::{chosen, roots, Lookup};

/// An icon asked for: its name or file, and the size in pixels.
type Key = (String, u32);

enum Slot {
    Asked,
    Ready(TextureHandle),
    Missing,
}

pub struct Icons {
    slots: HashMap<Key, Slot>,
    ask: mpsc::Sender<Key>,
    heard: mpsc::Receiver<(Key, Option<ColorImage>)>,
}

impl Icons {
    /// Icons of the theme chosen for the desktop.
    pub fn new(ctx: Context) -> Self {
        let (ask, jobs) = mpsc::channel::<Key>();
        let (tell, heard) = mpsc::channel();
        std::thread::spawn(move || {
            let mut lookup: Option<Lookup> = None;
            while let Ok(key) = jobs.recv() {
                let lookup = lookup.get_or_insert_with(|| Lookup::new(&chosen(), roots()));
                let image = load(lookup, &key.0, key.1);
                if tell.send((key, image)).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self {
            slots: HashMap::new(),
            ask,
            heard,
        }
    }

    /// The icon called `name` (or in the file `name`) at `size` points; `None` until it is read,
    /// and for good when there is none.
    pub fn get(&mut self, ctx: &Context, name: &str, size: f32) -> Option<&TextureHandle> {
        while let Ok((key, image)) = self.heard.try_recv() {
            let slot = match image {
                Some(image) => Slot::Ready(ctx.load_texture(
                    format!("icon:{}:{}", key.0, key.1),
                    image,
                    TextureOptions::LINEAR,
                )),
                None => Slot::Missing,
            };
            self.slots.insert(key, slot);
        }
        let pixels = (size * ctx.pixels_per_point()).round().clamp(1.0, 1024.0) as u32;
        let key = (name.to_string(), pixels);
        if !self.slots.contains_key(&key) {
            // With the thread gone there is nothing to wait for.
            let asked = self.ask.send(key.clone()).is_ok();
            let slot = if asked { Slot::Asked } else { Slot::Missing };
            self.slots.insert(key.clone(), slot);
        }
        match self.slots.get(&key) {
            Some(Slot::Ready(texture)) => Some(texture),
            _ => None,
        }
    }

    /// Paints the icon in `rect`. `false` when it is not there (yet), for the caller to draw
    /// something else.
    pub fn paint(&mut self, ui: &Ui, rect: Rect, name: &str) -> bool {
        match self.get(ui.ctx(), name, rect.width()) {
            Some(texture) => {
                let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                ui.painter().image(texture.id(), rect, uv, Color32::WHITE);
                true
            }
            None => false,
        }
    }
}

fn load(lookup: &Lookup, name: &str, size: u32) -> Option<ColorImage> {
    let path = if theme::is_path(name) {
        std::path::PathBuf::from(name)
    } else {
        lookup.find(name, size)?
    };
    let side = i32::try_from(size).ok()?;
    let pixbuf = gdk_pixbuf::Pixbuf::from_file_at_size(path, side, side).ok()?;
    image(
        &pixbuf.read_pixel_bytes(),
        pixbuf.width(),
        pixbuf.height(),
        pixbuf.rowstride(),
        pixbuf.n_channels(),
    )
}

/// The pixels of a picture, rows of `stride` bytes and `channels` to a pixel, centred on a square.
fn image(bytes: &[u8], width: i32, height: i32, stride: i32, channels: i32) -> Option<ColorImage> {
    let (width, height) = (usize::try_from(width).ok()?, usize::try_from(height).ok()?);
    let (stride, channels) = (
        usize::try_from(stride).ok()?,
        usize::try_from(channels).ok()?,
    );
    let side = width.max(height);
    if side == 0 || !(3..=4).contains(&channels) {
        return None;
    }
    let mut pixels = vec![0u8; side * side * 4];
    let (left, top) = ((side - width) / 2, (side - height) / 2);
    for y in 0..height {
        for x in 0..width {
            let from =
                bytes.get(y * stride + x * channels..y * stride + x * channels + channels)?;
            let to = ((y + top) * side + x + left) * 4;
            pixels[to..to + 3].copy_from_slice(&from[..3]);
            pixels[to + 3] = if channels == 4 { from[3] } else { 255 };
        }
    }
    Some(ColorImage::from_rgba_unmultiplied([side, side], &pixels))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_narrow_picture_is_centred_on_a_square() {
        // One column, two rows, three channels, rows padded to four bytes.
        let image = image(&[255, 0, 0, 0, 0, 255, 0], 1, 2, 4, 3).expect("an image");
        assert_eq!(image.size, [2, 2]);
        assert_eq!(image.pixels[0], Color32::from_rgb(255, 0, 0));
        assert_eq!(image.pixels[1], Color32::TRANSPARENT);
        assert_eq!(image.pixels[2], Color32::from_rgb(0, 255, 0));
    }
}
