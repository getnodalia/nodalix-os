// SPDX-License-Identifier: GPL-3.0-or-later
//! Pictures as pixels: what the icon drawings, the image files and the system's thumbnailers give,
//! in the form the window uploads.

use std::path::Path;

use gdk_pixbuf::Pixbuf;

/// An image as straight (not premultiplied) RGBA, row after row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

impl Picture {
    pub fn color_image(&self) -> egui::ColorImage {
        egui::ColorImage::from_rgba_unmultiplied([self.width, self.height], &self.rgba)
    }
}

/// The pixels of a pixbuf, whatever its layout.
pub fn from_pixbuf(pixbuf: &Pixbuf) -> Option<Picture> {
    let width = usize::try_from(pixbuf.width()).ok()?;
    let height = usize::try_from(pixbuf.height()).ok()?;
    let channels = usize::try_from(pixbuf.n_channels()).ok()?;
    let stride = usize::try_from(pixbuf.rowstride()).ok()?;
    if width == 0 || height == 0 || pixbuf.bits_per_sample() != 8 || !(3..=4).contains(&channels) {
        return None;
    }
    let bytes = pixbuf.read_pixel_bytes();
    let mut rgba = Vec::with_capacity(width * height * 4);
    for row in 0..height {
        let line = bytes.get(row * stride..row * stride + width * channels)?;
        for pixel in line.chunks_exact(channels) {
            rgba.extend_from_slice(&pixel[..3]);
            rgba.push(if channels == 4 { pixel[3] } else { 255 });
        }
    }
    Some(Picture {
        width,
        height,
        rgba,
    })
}

/// The picture in `path`, scaled to fit `size` pixels, turned the way its metadata says.
pub fn load(path: &Path, size: i32) -> Option<Picture> {
    let pixbuf = Pixbuf::from_file_at_scale(path, size, size, true).ok()?;
    from_pixbuf(&pixbuf.apply_embedded_orientation().unwrap_or(pixbuf))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drawing_becomes_pixels_of_the_size_asked_for() {
        let dir = std::env::temp_dir().join(format!("nodalix-pictures-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a folder");
        let file = dir.join("square.svg");
        std::fs::write(
            &file,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10" fill="#ff0000"/></svg>"##,
        )
        .expect("a drawing");
        let picture = load(&file, 20).expect("a picture");
        assert_eq!((picture.width, picture.height), (20, 20));
        assert_eq!(&picture.rgba[..4], &[255, 0, 0, 255]);
        let _ = std::fs::remove_dir_all(dir);
    }
}
