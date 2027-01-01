// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared pointer artwork for physical outputs and the nested desktop.

use std::{collections::HashMap, path::Path, process::Command};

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
const DEFAULT_SIZE: u32 = 30;
const PACKAGED: &str = "/usr/share/nodalix/cursor-theme/Nodalix/cursors";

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
    nodalix: bool,
    size: u32,
    loaded: HashMap<(CursorIcon, u32), Picture>,
}

impl Cursors {
    /// The theme and size the desktop uses, unless `XCURSOR_*` say otherwise.
    pub fn new() -> Self {
        let theme = std::env::var("XCURSOR_THEME")
            .ok()
            .filter(|name| !name.trim().is_empty())
            .or_else(|| setting("cursor-theme"))
            .unwrap_or_else(|| "Nodalix".into());
        let size = std::env::var("XCURSOR_SIZE")
            .ok()
            .and_then(|value| valid_size(&value))
            .or_else(|| setting("cursor-size").and_then(|value| valid_size(&value)))
            .unwrap_or(DEFAULT_SIZE);
        Cursors {
            nodalix: theme == "Nodalix",
            theme: xcursor::CursorTheme::load(&theme),
            size,
            loaded: HashMap::new(),
        }
    }

    pub fn picture(&mut self, icon: CursorIcon, scale: u32) -> &Picture {
        let scale = scale.clamp(1, 4);
        let (theme, size) = (&self.theme, self.size * scale);
        self.loaded.entry((icon, scale)).or_insert_with(|| {
            let load = |shape: CursorIcon| {
                let names = std::iter::once(shape.name()).chain(shape.alt_names().iter().copied());
                resolve(
                    names,
                    self.nodalix,
                    shape == CursorIcon::Default,
                    |name| theme.load_icon_with_depth(name),
                    |path| read_image(path, size),
                    Path::new(PACKAGED),
                )
            };
            load(icon)
                .or_else(|| {
                    (icon != CursorIcon::Default)
                        .then(|| load(CursorIcon::Default))
                        .flatten()
                })
                .map(|best| {
                    Picture::new(
                        &best.pixels_rgba,
                        (best.width, best.height),
                        (best.xhot, best.yhot),
                        scale,
                    )
                })
                .or_else(|| {
                    let (pixels, hotspot) = bundled_arrow(size)?;
                    Some(Picture::new(&pixels, (size, size), hotspot, scale))
                })
                .unwrap_or_else(|| Picture::new(&arrow(), (ARROW_SIDE, ARROW_SIDE), (1, 1), 1))
        })
    }
}

fn valid_size(value: &str) -> Option<u32> {
    value.parse().ok().filter(|v| (8..=256).contains(v))
}

fn read_image(path: &Path, size: u32) -> Option<xcursor::parser::Image> {
    let file = std::fs::read(path).ok()?;
    xcursor::parser::parse_xcursor(&file)?
        .into_iter()
        .filter(|i| i.xhot < i.width && i.yhot < i.height)
        .min_by_key(|image| image.size.abs_diff(size))
}

/// The package owns the installed artwork even while a session's symlinks
/// are being refreshed. Explicit themes keep their own inheritance order.
fn resolve<'a, T>(
    names: impl Iterator<Item = &'a str>,
    nodalix: bool,
    arrow: bool,
    lookup: impl Fn(&str) -> Option<(std::path::PathBuf, usize)>,
    read: impl Fn(&Path) -> Option<T>,
    packaged: &Path,
) -> Option<T> {
    let mut inherited = None;
    for name in names {
        if let Some((path, depth)) = lookup(name) {
            if depth == 0 || !nodalix {
                if let Some(picture) = read(&path) {
                    return Some(picture);
                }
            } else if !arrow && inherited.is_none() {
                inherited = Some(path);
            }
        }
        if nodalix && let Some(picture) = read(&packaged.join(name)) {
            return Some(picture);
        }
    }
    inherited.and_then(|path| read(&path))
}

/// Match the alpha convention of Xcursor before resampling the official
/// 24-unit artwork. Its click point is (4, 2), rounded down by build.py.
fn bundled_arrow(side: u32) -> Option<(Vec<u8>, (u32, u32))> {
    let mut source = image::load_from_memory_with_format(
        include_bytes!("../assets/nodalix-arrow.png"),
        image::ImageFormat::Png,
    )
    .ok()?
    .into_rgba8();
    for pixel in source.pixels_mut() {
        let [r, g, b, a] = pixel.0;
        let premultiply = |c| ((u16::from(c) * u16::from(a) + 127) / 255) as u8;
        pixel.0 = [premultiply(b), premultiply(g), premultiply(r), a];
    }
    let pixels =
        image::imageops::resize(&source, side, side, image::imageops::FilterType::Triangle);
    Some((pixels.into_raw(), (side * 4 / 24, side * 2 / 24)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_or_broken_links_use_the_payload_before_inherited_artwork() {
        let paths = |name: &str| Some((Path::new("other").join(name), 1));
        let base = Path::new("package");
        let read = |file: &Path| (file != base.join("default")).then(|| file.to_path_buf());
        let names = || ["default", "left_ptr"].into_iter();
        assert_eq!(
            resolve(names(), true, true, paths, read, base),
            Some(base.join("left_ptr"))
        );
        assert_eq!(
            resolve(names(), false, true, paths, read, base),
            Some(Path::new("other/default").into())
        );
        let custom = |name: &str| Some((Path::new("custom").join(name), 0));
        assert_eq!(
            resolve(names(), true, true, custom, read, base),
            Some(Path::new("custom/default").into())
        );
        let missing = |_: &Path| None::<()>;
        assert_eq!(resolve(names(), true, true, paths, missing, base), None);
    }

    #[test]
    fn bundled_pointer_keeps_the_accent_and_the_declared_hotspot() {
        for (size, hot) in [(24, (4, 2)), (30, (5, 2)), (60, (10, 5)), (120, (20, 10))] {
            let (pixels, hotspot) = bundled_arrow(size).unwrap();
            assert_eq!(hotspot, hot);
            assert_eq!(pixels.len(), (size * size * 4) as usize);
            let pixels = pixels.as_chunks::<4>().0;
            assert!(pixels.iter().all(|[b, g, r, a]| b <= a && g <= a && r <= a));
            assert!(
                pixels
                    .iter()
                    .any(|&[b, g, r, a]| b > 185 && g > 155 && r < 100 && a > 240)
            );
        }
        assert_eq!(valid_size("30"), Some(30));
        for value in ["7", "257", "-1", ""] {
            assert_eq!(valid_size(value), None);
        }
    }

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
