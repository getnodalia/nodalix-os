//! The pixels of pictures, with no window: reading a file, turning its pixels into the next
//! version (resized, drawn on) and writing it back. Turning, flipping, cropping and adjusting are
//! in `vista_core::raster`. Drawing is done on the pixels with cairo, so that what is saved is
//! what is on the screen.

use std::path::Path;

use gdk_pixbuf::Pixbuf;
use vista_core::raster::{arrow_barbs, Raster, MAX_PIXELS};

use crate::fsutil::{finish, temp_for};

/// Pictures are previewed (while a slider moves) at no more than this many pixels.
const PREVIEW_PIXELS: usize = 1_500_000;

/// One drawn mark, in picture pixels.
#[derive(Clone, Debug)]
pub enum Shape {
    Pen(Vec<(f64, f64)>),
    Arrow((f64, f64), (f64, f64)),
    Rectangle((f64, f64), (f64, f64)),
    Ellipse((f64, f64), (f64, f64)),
    Text((f64, f64), String),
}

/// Red, green, blue and alpha.
pub type Ink = [u8; 4];

/// Reads a picture, the right way up as its camera meant.
pub fn open(path: &Path) -> Result<Raster, String> {
    // The size is read before the pixels: a small file can ask for an enormous picture.
    if let Some((_, width, height)) = Pixbuf::file_info(path) {
        let pixels = i64::from(width.max(0)) * i64::from(height.max(0));
        if pixels > MAX_PIXELS as i64 {
            return Err("too large".into());
        }
    }
    let pixbuf = Pixbuf::from_file(path).map_err(|e| e.message().to_string())?;
    let pixbuf = pixbuf.apply_embedded_orientation().unwrap_or(pixbuf);
    raster_of(&pixbuf).ok_or_else(|| "no pixels".into())
}

fn raster_of(pixbuf: &Pixbuf) -> Option<Raster> {
    let (w, h) = (
        usize::try_from(pixbuf.width()).ok()?,
        usize::try_from(pixbuf.height()).ok()?,
    );
    let stride = usize::try_from(pixbuf.rowstride()).ok()?;
    let channels = usize::try_from(pixbuf.n_channels()).ok()?;
    if channels < 3 || pixbuf.bits_per_sample() != 8 {
        return None;
    }
    let data = pixbuf.read_pixel_bytes();
    let mut rgba = Vec::with_capacity(w.checked_mul(h)?.checked_mul(4)?);
    for row in 0..h {
        let line = data.get(row * stride..row * stride + w * channels)?;
        for px in line.chunks_exact(channels) {
            let alpha = if channels == 4 { px[3] } else { 255 };
            rgba.extend_from_slice(&[px[0], px[1], px[2], alpha]);
        }
    }
    Raster::new(w, h, rgba)
}

fn pixbuf_of(raster: &Raster) -> Option<Pixbuf> {
    let bytes = glib::Bytes::from(raster.rgba());
    Some(Pixbuf::from_bytes(
        &bytes,
        gdk_pixbuf::Colorspace::Rgb,
        true,
        8,
        i32::try_from(raster.width()).ok()?,
        i32::try_from(raster.height()).ok()?,
        i32::try_from(raster.width() * 4).ok()?,
    ))
}

/// The format a file name asks for, among the ones that can be written.
pub fn format_of(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("png"),
        "jpg" | "jpeg" => Some("jpeg"),
        "webp" => Some("webp"),
        "tif" | "tiff" => Some("tiff"),
        "bmp" => Some("bmp"),
        _ => None,
    }
}

/// Writes the picture to `dest` in the format its name asks for, beside it first.
pub fn save(raster: &Raster, dest: &Path) -> Result<(), String> {
    let format = format_of(dest).ok_or("no format")?;
    let pixbuf = pixbuf_of(raster).ok_or("no pixels")?;
    let temp = temp_for(dest);
    let options: &[(&str, &str)] = if format == "jpeg" {
        &[("quality", "92")]
    } else {
        &[]
    };
    if let Err(e) = pixbuf.savev(&temp, format, options) {
        let _ = std::fs::remove_file(&temp);
        return Err(e.message().to_string());
    }
    finish(&temp, dest)
}

/// A copy small enough to adjust while a slider moves.
pub fn shrunk(r: &Raster) -> Raster {
    fitted(r, PREVIEW_PIXELS)
}

/// The picture at no more than `pixels` pixels.
pub fn fitted(r: &Raster, pixels: usize) -> Raster {
    let now = r.width() * r.height();
    if now <= pixels {
        return r.clone();
    }
    let factor = (now as f64 / pixels as f64).sqrt();
    let (w, h) = (
        ((r.width() as f64 / factor) as usize).max(1),
        ((r.height() as f64 / factor) as usize).max(1),
    );
    resized(r, w as i32, h as i32).unwrap_or_else(|| r.clone())
}

pub fn resized(r: &Raster, width: i32, height: i32) -> Option<Raster> {
    if width < 1 || height < 1 {
        return None;
    }
    let scaled = pixbuf_of(r)?.scale_simple(width, height, gdk_pixbuf::InterpType::Bilinear)?;
    raster_of(&scaled)
}

/// The thickness of a stroke for a picture of this size, so that it shows on a photo and on an icon.
pub fn stroke_for(width: usize, height: usize) -> f64 {
    (width.max(height) as f64 / 220.0).max(2.0)
}

/// The picture as Cairo keeps one: multiplied by its alpha, blue first.
fn surface(r: &Raster) -> Option<cairo::ImageSurface> {
    let (w, h) = (
        i32::try_from(r.width()).ok()?,
        i32::try_from(r.height()).ok()?,
    );
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).ok()?;
    {
        let stride = surface.stride() as usize;
        let mut data = surface.data().ok()?;
        for (y, row) in r.rgba().chunks_exact(r.width() * 4).enumerate() {
            for (x, &[r, g, b, alpha]) in row.as_chunks::<4>().0.iter().enumerate() {
                let a = u32::from(alpha);
                let m = |c: u8| ((u32::from(c) * a + 127) / 255) as u8;
                let at = y * stride + x * 4;
                data[at..at + 4].copy_from_slice(&[m(b), m(g), m(r), alpha]);
            }
        }
    }
    Some(surface)
}

/// Writes `r` to `dest` as a PDF of one page of `paper` (in points), on its side when the
/// picture is wider than tall, ready to print.
pub fn page(r: &Raster, dest: &Path, paper: (f64, f64)) -> Result<(), String> {
    let size = (r.width() as f64, r.height() as f64);
    let paper = if size.0 > size.1 {
        (paper.1, paper.0)
    } else {
        paper
    };
    let picture = surface(r).ok_or_else(|| "the picture is too large".to_string())?;
    let write = || -> Result<(), cairo::Error> {
        let pdf = cairo::PdfSurface::new(paper.0, paper.1, dest)?;
        let cr = cairo::Context::new(&pdf)?;
        let (scale, x, y) = vista_core::print::fit(size, paper, false);
        cr.translate(x, y);
        cr.scale(scale, scale);
        cr.set_source_surface(&picture, 0.0, 0.0)?;
        cr.paint()?;
        cr.show_page()?;
        pdf.finish();
        Ok(())
    };
    write().map_err(|e| e.to_string())
}

pub fn draw(r: &Raster, shape: &Shape, ink: Ink) -> Option<Raster> {
    let mut surface = surface(r)?;
    {
        let cr = cairo::Context::new(&surface).ok()?;
        paint_shape(&cr, shape, ink, stroke_for(r.width(), r.height()));
    }
    surface.flush();
    let stride = surface.stride() as usize;
    let data = surface.data().ok()?;
    let mut rgba = Vec::with_capacity(r.rgba().len());
    for y in 0..r.height() {
        for x in 0..r.width() {
            let at = y * stride + x * 4;
            let (b, g, rr, a) = (data[at], data[at + 1], data[at + 2], data[at + 3]);
            let un = |c: u8| {
                if a == 0 {
                    0
                } else {
                    ((u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8
                }
            };
            rgba.extend_from_slice(&[un(rr), un(g), un(b), a]);
        }
    }
    Raster::new(r.width(), r.height(), rgba)
}

/// Draws one mark with `cr`, whose units are picture pixels.
fn paint_shape(cr: &cairo::Context, shape: &Shape, ink: Ink, width: f64) {
    let [red, green, blue, alpha] = ink.map(|c| f64::from(c) / 255.0);
    cr.set_source_rgba(red, green, blue, alpha);
    cr.set_line_width(width);
    cr.set_line_cap(cairo::LineCap::Round);
    cr.set_line_join(cairo::LineJoin::Round);
    match shape {
        Shape::Pen(points) => {
            if let Some((first, rest)) = points.split_first() {
                cr.move_to(first.0, first.1);
                for p in rest {
                    cr.line_to(p.0, p.1);
                }
                let _ = cr.stroke();
            }
        }
        Shape::Arrow(from, to) => {
            cr.move_to(from.0, from.1);
            cr.line_to(to.0, to.1);
            let _ = cr.stroke();
            if let Some([a, b]) = arrow_barbs(*from, *to, width * 5.0) {
                cr.move_to(a.0, a.1);
                cr.line_to(to.0, to.1);
                cr.line_to(b.0, b.1);
                let _ = cr.stroke();
            }
        }
        Shape::Rectangle(a, b) => {
            cr.rectangle(
                a.0.min(b.0),
                a.1.min(b.1),
                (b.0 - a.0).abs(),
                (b.1 - a.1).abs(),
            );
            let _ = cr.stroke();
        }
        Shape::Ellipse(a, b) => {
            let (rx, ry) = ((b.0 - a.0).abs() / 2.0, (b.1 - a.1).abs() / 2.0);
            if rx > 0.0 && ry > 0.0 {
                let _ = cr.save();
                cr.translate((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
                cr.scale(rx, ry);
                cr.arc(0.0, 0.0, 1.0, 0.0, std::f64::consts::TAU);
                let _ = cr.restore();
                let _ = cr.stroke();
            }
        }
        Shape::Text(at, text) => {
            // Large enough to read on the picture: a thirtieth of its longer side, at least 14.
            let size = (width * 220.0 / 30.0).max(14.0);
            cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
            cr.set_font_size(size);
            cr.move_to(at.0, at.1 + size);
            let _ = cr.show_text(text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(w: usize, h: usize, px: [u8; 4]) -> Raster {
        Raster::new(w, h, px.repeat(w * h)).expect("a picture")
    }

    fn at(r: &Raster, x: usize, y: usize) -> [u8; 4] {
        let i = (y * r.width() + x) * 4;
        [
            r.rgba()[i],
            r.rgba()[i + 1],
            r.rgba()[i + 2],
            r.rgba()[i + 3],
        ]
    }

    #[test]
    fn the_formats_that_can_be_written() {
        for (name, want) in [
            ("a.png", Some("png")),
            ("a.JPG", Some("jpeg")),
            ("a.jpeg", Some("jpeg")),
            ("a.webp", Some("webp")),
            ("a.tif", Some("tiff")),
            ("a.bmp", Some("bmp")),
            ("a.svg", None),
            ("a.heic", None),
            ("a", None),
        ] {
            assert_eq!(format_of(Path::new(name)), want, "{name}");
        }
    }

    #[test]
    fn a_rectangle_is_drawn_on_the_pixels_and_the_rest_is_left() {
        let white = flat(100, 100, [255, 255, 255, 255]);
        let red = [255, 0, 0, 255];
        let out = draw(&white, &Shape::Rectangle((20.0, 20.0), (80.0, 80.0)), red).expect("drawn");
        // On the outline: red. Inside and outside it: as before.
        assert_eq!(at(&out, 20, 50), [255, 0, 0, 255]);
        assert_eq!(at(&out, 50, 50), [255, 255, 255, 255]);
        assert_eq!(at(&out, 5, 5), [255, 255, 255, 255]);
        assert_eq!((out.width(), out.height()), (100, 100));
    }

    #[test]
    fn drawing_keeps_transparent_pixels_transparent() {
        let clear = flat(50, 50, [0, 0, 0, 0]);
        let red = [255, 0, 0, 255];
        let out = draw(&clear, &Shape::Arrow((5.0, 5.0), (30.0, 30.0)), red).expect("drawn");
        assert_eq!(at(&out, 45, 5), [0, 0, 0, 0]);
        // On the line, the colour comes out as it was chosen, not darkened by the alpha.
        assert_eq!(at(&out, 17, 17)[3], 255);
        assert_eq!(&at(&out, 17, 17)[..3], &[255, 0, 0]);
    }

    #[test]
    fn a_pen_stroke_and_text_leave_marks() {
        let white = flat(200, 200, [255, 255, 255, 255]);
        let black = [0, 0, 0, 255];
        let pen = draw(
            &white,
            &Shape::Pen(vec![(10.0, 10.0), (100.0, 100.0)]),
            black,
        )
        .expect("drawn");
        assert_ne!(pen, white);
        let text =
            draw(&white, &Shape::Text((10.0, 10.0), "Hi".to_string()), black).expect("drawn");
        assert_ne!(text, white);
    }

    #[test]
    fn resizing_gives_the_size_asked_for() {
        let r = flat(40, 20, [10, 20, 30, 255]);
        let small = resized(&r, 20, 10).expect("resized");
        assert_eq!((small.width(), small.height()), (20, 10));
        assert_eq!(at(&small, 3, 3), [10, 20, 30, 255]);
        assert!(resized(&r, 0, 10).is_none());
    }

    #[test]
    fn a_picture_survives_being_saved_and_opened() {
        let r = flat(8, 4, [200, 100, 50, 255]);
        let dir = std::env::temp_dir().join(format!("vista-pixels-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a folder");
        for name in ["out.png", "out.tiff", "out.bmp"] {
            let file = dir.join(name);
            save(&r, &file).expect("written");
            let back = open(&file).expect("read back");
            assert_eq!((back.width(), back.height()), (8, 4), "{name}");
            assert_eq!(&back.rgba()[..3], &[200, 100, 50], "{name}");
        }
        assert!(save(&r, &dir.join("out.svg")).is_err());
        assert!(open(&dir.join("missing.png")).is_err());
        std::fs::write(dir.join("broken.png"), b"not a picture").expect("written");
        assert!(open(&dir.join("broken.png")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn strokes_grow_with_the_picture_but_never_vanish() {
        assert_eq!(stroke_for(100, 100), 2.0);
        assert!(stroke_for(4400, 3000) > stroke_for(1100, 800));
    }
}
