// SPDX-License-Identifier: GPL-3.0-or-later
//! The few things the engine draws itself that are not programs: round cards and names.
//! Pixels are ARGB as the renderer takes them, with the colour already multiplied by how
//! solid it is.

use std::{
    cell::{OnceCell, RefCell},
    collections::HashMap,
    process::Command,
};

use ab_glyph::{Font, FontVec, Glyph, PxScale, ScaleFont, point};
use nodalia_theme::Rgba;
use smithay::{
    backend::{allocator::Fourcc, renderer::element::memory::MemoryRenderBuffer},
    utils::Transform,
};

/// One pixel of `color` over nothing, `cover` of it, from 0 to 1.
fn ink(color: Rgba, cover: f32) -> [u8; 4] {
    let alpha = f32::from(color.a) / 255.0 * cover.clamp(0.0, 1.0);
    let part = |value: u8| (f32::from(value) * alpha).round() as u8;
    [
        part(color.b),
        part(color.g),
        part(color.r),
        (alpha * 255.0).round() as u8,
    ]
}

/// A rectangle with round corners, smooth at the edge.
pub fn rounded(size: (i32, i32), radius: i32, color: Rgba) -> Vec<u8> {
    let (width, height) = (size.0.max(0), size.1.max(0));
    let radius = radius.clamp(0, width.min(height) / 2);
    let edge = radius as f32;
    let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            // How far the middle of the pixel is past the middle of the nearest corner.
            let past = |at: i32, length: i32| {
                let at = at as f32 + 0.5;
                (edge - at).max(at - (length as f32 - edge)).max(0.0)
            };
            let out = past(x, width).hypot(past(y, height));
            let cover = if out > 0.0 { edge + 0.5 - out } else { 1.0 };
            pixels.extend(ink(color, cover));
        }
    }
    pixels
}

/// `text`, cut short with an ellipsis if it is wider than `room` as `width` measures it.
pub fn fit(text: &str, room: f32, width: impl Fn(&str) -> f32) -> String {
    if width(text) <= room {
        return text.to_string();
    }
    let mut kept = String::new();
    for letter in text.chars() {
        let mut longer = kept.clone();
        longer.push(letter);
        if width(&format!("{}…", longer.trim_end())) > room {
            break;
        }
        kept = longer;
    }
    format!("{}…", kept.trim_end())
}

/// The desktop's font, if it can be found and read.
pub struct Type(Option<FontVec>);

/// A line of text as a picture.
pub struct Line {
    pub pixels: Vec<u8>,
    pub size: (i32, i32),
}

impl Type {
    pub fn desktop() -> Self {
        let font = Command::new("fc-match")
            .args(["--format=%{file}", "Adwaita Sans"])
            .output()
            .ok()
            .and_then(|answer| String::from_utf8(answer.stdout).ok())
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|data| FontVec::try_from_vec(data).ok());
        if font.is_none() {
            tracing::warn!("no font found: windows go without names");
        }
        Self(font)
    }

    /// One line of letters `height` pixels tall, no wider than `room`.
    pub fn line(&self, text: &str, height: f32, room: f32, color: Rgba) -> Option<Line> {
        let font = self.0.as_ref()?;
        let scale = font
            .pt_to_px_scale(height * 0.75)
            .unwrap_or_else(|| PxScale::from(height));
        let scaled = font.as_scaled(scale);
        let place = |text: &str| {
            let mut glyphs: Vec<Glyph> = Vec::new();
            let mut x = 0.0;
            let mut last = None;
            for letter in text.chars().filter(|letter| !letter.is_control()) {
                let id = font.glyph_id(letter);
                if let Some(last) = last {
                    x += scaled.kern(last, id);
                }
                glyphs.push(id.with_scale_and_position(scale, point(x, scaled.ascent())));
                x += scaled.h_advance(id);
                last = Some(id);
            }
            (glyphs, x)
        };
        let text = fit(text, room, |text| place(text).1);
        let (glyphs, width) = place(&text);
        let size = (
            (width.ceil() as i32).max(1),
            (scaled.ascent() - scaled.descent()).ceil() as i32,
        );
        let mut cover = vec![0.0_f32; size.0 as usize * size.1 as usize];
        for glyph in glyphs {
            let Some(outline) = font.outline_glyph(glyph) else {
                continue;
            };
            let bounds = outline.px_bounds();
            outline.draw(|x, y, much| {
                let x = bounds.min.x as i32 + x as i32;
                let y = bounds.min.y as i32 + y as i32;
                if (0..size.0).contains(&x) && (0..size.1).contains(&y) {
                    let at = (y * size.0 + x) as usize;
                    cover[at] = (cover[at] + much).min(1.0);
                }
            });
        }
        let pixels = cover
            .into_iter()
            .flat_map(|much| ink(color, much))
            .collect();
        Some(Line { pixels, size })
    }
}

/// How many pictures are kept before they are all drawn again.
const KEPT: usize = 256;

#[derive(Clone, PartialEq, Eq, Hash)]
enum Key {
    Card((i32, i32), i32, [u8; 4]),
    Name(String, i32, i32, [u8; 4]),
}

/// A picture ready for the renderer, and its size in pixels.
pub type Drawn = (MemoryRenderBuffer, (i32, i32));

/// The pictures drawn so far, so that each is drawn once.
#[derive(Default)]
pub struct Pictures {
    font: OnceCell<Type>,
    made: RefCell<HashMap<Key, Drawn>>,
}

fn buffer(pixels: &[u8], size: (i32, i32)) -> MemoryRenderBuffer {
    MemoryRenderBuffer::from_slice(pixels, Fourcc::Argb8888, size, 1, Transform::Normal, None)
}

impl Pictures {
    fn kept(
        &self,
        key: Key,
        draw: impl FnOnce() -> Option<(Vec<u8>, (i32, i32))>,
    ) -> Option<Drawn> {
        if let Some(made) = self.made.borrow().get(&key) {
            return Some(made.clone());
        }
        let (pixels, size) = draw()?;
        let made = (buffer(&pixels, size), size);
        let mut kept = self.made.borrow_mut();
        if kept.len() >= KEPT {
            kept.clear();
        }
        kept.insert(key, made.clone());
        Some(made)
    }

    /// A round card of `size` pixels.
    pub fn card(&self, size: (i32, i32), radius: i32, color: Rgba) -> Option<Drawn> {
        let key = Key::Card(size, radius, [color.r, color.g, color.b, color.a]);
        self.kept(key, || {
            (size.0 > 0 && size.1 > 0).then(|| (rounded(size, radius, color), size))
        })
    }

    /// A line of text `height` pixels tall, no wider than `room` pixels.
    pub fn name(&self, text: &str, height: i32, room: i32, color: Rgba) -> Option<Drawn> {
        let key = Key::Name(
            text.to_string(),
            height,
            room,
            [color.r, color.g, color.b, color.a],
        );
        self.kept(key, || {
            let font = self.font.get_or_init(Type::desktop);
            font.line(text, height as f32, room as f32, color)
                .map(|line| (line.pixels, line.size))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: Rgba = Rgba {
        r: 255,
        g: 255,
        b: 255,
        a: 255,
    };

    fn pixel(data: &[u8], width: i32, x: i32, y: i32) -> &[u8] {
        let at = usize::try_from((y * width + x) * 4).expect("inside");
        &data[at..at + 4]
    }

    #[test]
    fn a_round_rectangle_is_clear_at_its_corners_and_solid_inside() {
        let data = rounded((40, 20), 8, WHITE);
        assert_eq!(data.len(), 40 * 20 * 4);
        assert_eq!(pixel(&data, 40, 0, 0), [0, 0, 0, 0]);
        assert_eq!(pixel(&data, 40, 39, 19), [0, 0, 0, 0]);
        assert_eq!(pixel(&data, 40, 20, 10), [255, 255, 255, 255]);
        assert_eq!(pixel(&data, 40, 20, 0), [255, 255, 255, 255]);
        assert_eq!(pixel(&data, 40, 0, 10), [255, 255, 255, 255]);
    }

    #[test]
    fn colour_comes_multiplied_by_how_solid_it_is() {
        let half = Rgba {
            r: 200,
            g: 100,
            b: 0,
            a: 128,
        };
        let data = rounded((4, 4), 0, half);
        assert_eq!(pixel(&data, 4, 1, 1), [0, 50, 100, 128]);
    }

    #[test]
    fn a_long_name_ends_in_an_ellipsis() {
        let width = |text: &str| text.chars().count() as f32 * 10.0;
        assert_eq!(fit("Notas", 100.0, width), "Notas");
        assert_eq!(fit("Calculadora científica", 100.0, width), "Calculado…");
        assert_eq!(fit("Una ventana", 45.0, width), "Una…");
        assert_eq!(fit("Notas", 5.0, width), "…");
    }
}
