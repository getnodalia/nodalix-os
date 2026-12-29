// SPDX-License-Identifier: GPL-3.0-or-later
//! The pointer on the real screens, from the desktop's cursor theme. Inside another desktop
//! that one draws it.

use std::{collections::HashMap, process::Command};

use smithay::{
    backend::{allocator::Fourcc, renderer::element::memory::MemoryRenderBuffer},
    input::pointer::CursorIcon,
    utils::{Logical, Point, Transform},
};

/// A ready pointer picture and the point of it that clicks.
pub struct Picture {
    pub buffer: MemoryRenderBuffer,
    pub hotspot: Point<f64, Logical>,
}

impl Picture {
    /// `pixels` in the byte order of a cursor file (blue, green, red, alpha).
    fn new(pixels: &[u8], size: (u32, u32), hotspot: (u32, u32), scale: u32) -> Self {
        let side = |value: u32| i32::try_from(value).unwrap_or_default();
        Picture {
            buffer: MemoryRenderBuffer::from_slice(
                pixels,
                Fourcc::Argb8888,
                (side(size.0), side(size.1)),
                side(scale),
                Transform::Normal,
                None,
            ),
            hotspot: (
                f64::from(hotspot.0) / f64::from(scale),
                f64::from(hotspot.1) / f64::from(scale),
            )
                .into(),
        }
    }
}

const ARROW_SIDE: u32 = 24;

/// An arrow of the engine's own, for when the theme has nothing: there is always a pointer.
fn arrow() -> Vec<u8> {
    let inside = |x: i32, y: i32| x >= 0 && y >= 0 && x <= y * 7 / 10 && y < 18;
    let mut pixels = vec![0; (ARROW_SIDE * ARROW_SIDE * 4) as usize];
    for (index, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let index = i32::try_from(index).unwrap_or_default();
        let side = i32::try_from(ARROW_SIDE).unwrap_or_default();
        let (x, y) = (index % side - 1, index / side - 1);
        if inside(x, y) {
            pixel.copy_from_slice(&[255, 255, 255, 255]);
        } else if (-1..=1).any(|dx| (-1..=1).any(|dy| inside(x + dx, y + dy))) {
            pixel.copy_from_slice(&[0, 0, 0, 255]);
        }
    }
    pixels
}

/// A value of the desktop's interface settings, without its quotes.
fn setting(key: &str) -> Option<String> {
    let output = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", key])
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    let value = String::from_utf8_lossy(&output.stdout)
        .trim()
        .trim_matches('\'')
        .to_owned();
    (!value.is_empty()).then_some(value)
}

pub struct Cursors {
    theme: xcursor::CursorTheme,
    size: u32,
    loaded: HashMap<(CursorIcon, u32), Picture>,
}

impl Cursors {
    /// The theme and size the desktop uses, unless `XCURSOR_*` say otherwise.
    pub fn new() -> Self {
        let theme = std::env::var("XCURSOR_THEME")
            .ok()
            .or_else(|| setting("cursor-theme"))
            .unwrap_or_else(|| "Nodalix".into());
        let size = std::env::var("XCURSOR_SIZE")
            .ok()
            .or_else(|| setting("cursor-size"))
            .and_then(|size| size.parse().ok())
            .filter(|size| (8..=256).contains(size))
            .unwrap_or(ARROW_SIDE);
        Cursors {
            theme: xcursor::CursorTheme::load(&theme),
            size,
            loaded: HashMap::new(),
        }
    }

    pub fn picture(&mut self, icon: CursorIcon, scale: u32) -> &Picture {
        let scale = scale.clamp(1, 4);
        let (theme, size) = (&self.theme, self.size * scale);
        self.loaded.entry((icon, scale)).or_insert_with(|| {
            std::iter::once(icon.name())
                .chain(icon.alt_names().iter().copied())
                .chain(["default", "left_ptr"])
                .find_map(|name| {
                    let file = std::fs::read(theme.load_icon(name)?).ok()?;
                    let images = xcursor::parser::parse_xcursor(&file)?;
                    let best = images
                        .into_iter()
                        .min_by_key(|image| image.size.abs_diff(size))?;
                    Some(Picture::new(
                        &best.pixels_rgba,
                        (best.width, best.height),
                        (best.xhot, best.yhot),
                        scale,
                    ))
                })
                .unwrap_or_else(|| Picture::new(&arrow(), (ARROW_SIDE, ARROW_SIDE), (1, 1), 1))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_spare_arrow_has_a_white_body_and_a_dark_edge() {
        let pixels = arrow();
        let at = |x: u32, y: u32| {
            let start = ((y * ARROW_SIDE + x) * 4) as usize;
            &pixels[start..start + 4]
        };
        assert_eq!(at(1, 1), [255, 255, 255, 255]);
        assert_eq!(at(0, 0), [0, 0, 0, 255]);
        assert_eq!(at(23, 0), [0, 0, 0, 0]);
    }
}
