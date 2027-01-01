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
const DEFAULT_SIZE: u32 = 28;

pub(crate) fn valid_size(value: &str) -> Option<u32> {
    value.trim().parse().ok().filter(|v| (8..=256).contains(v))
}

fn preferred_size(desktop: Option<&str>, environment: Option<&str>) -> u32 {
    // Older session managers may still export the former fixed size.
    desktop
        .and_then(valid_size)
        .or_else(|| environment.and_then(valid_size))
        .unwrap_or(DEFAULT_SIZE)
}

/// Use the next larger artwork when the theme has no exact match. The
/// nominal size of an Xcursor is not necessarily its bitmap dimensions.
fn fit(image: xcursor::parser::Image, target: u32, scale: u32) -> Option<Picture> {
    let source = image.size;
    if source == 0 || image.xhot >= image.width || image.yhot >= image.height {
        return None;
    }
    let resized = |v: u32| {
        let n = (u64::from(v) * u64::from(target) + u64::from(source / 2)) / u64::from(source);
        u32::try_from(n).ok().filter(|&x| x <= 1024)
    };
    let width = resized(image.width)?.max(1);
    let height = resized(image.height)?.max(1);
    let hot = (
        resized(image.xhot)?.min(width - 1),
        resized(image.yhot)?.min(height - 1),
    );
    if source == target {
        return Some(Picture::new(
            &image.pixels_rgba,
            (width, height),
            hot,
            scale,
        ));
    }
    let original = image::RgbaImage::from_raw(image.width, image.height, image.pixels_rgba)?;
    // Premultiplied BGRA, one resample per shape and scale, never per frame.
    let scaled = image::imageops::resize(
        &original,
        width,
        height,
        image::imageops::FilterType::Triangle,
    );
    Some(Picture::new(scaled.as_raw(), (width, height), hot, scale))
}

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

const INTERFACE: &str = "org.gnome.desktop.interface";
pub const SYNC: &str = "/usr/lib/nodalix/sync-session-cursor";

/// Use exactly the same artwork in client-drawn cursors and server-side shapes.
/// Clients inside a runtime may see only user icons. Retain their search paths.
fn search_path(current: Option<&std::ffi::OsStr>) -> std::ffi::OsString {
    use std::{env, path::PathBuf};
    let mut paths: Vec<PathBuf> = current
        .into_iter()
        .flat_map(env::split_paths)
        .filter(|p| !p.as_os_str().is_empty())
        .collect();
    let mut append = |path: PathBuf| {
        if path.is_absolute() && !paths.contains(&path) {
            paths.push(path);
        }
    };
    if let Some(home) = env::var_os("HOME").map(PathBuf::from) {
        append(home.join(".icons"));
        append(home.join(".local/share/icons"));
    }
    if let Some(data) = env::var_os("XDG_DATA_HOME").map(PathBuf::from) {
        append(data.join("icons"));
    }
    for path in [
        "/usr/share/nodalix/cursor-theme",
        "/usr/share/icons",
        "/usr/share/pixmaps",
    ] {
        append(PathBuf::from(path));
    }
    env::join_paths(paths).unwrap_or_else(|_| {
        "/usr/share/nodalix/cursor-theme:/usr/share/icons:/usr/share/pixmaps".into()
    })
}

fn selected_theme() -> String {
    crate::wallpaper::setting(INTERFACE, "cursor-theme")
        .or_else(|| {
            std::env::var("XCURSOR_THEME")
                .ok()
                .filter(|name| !name.trim().is_empty())
        })
        .unwrap_or_else(|| "Nodalix".into())
}

pub struct Cursors {
    name: String,
    paths: std::ffi::OsString,
    theme: xcursor::CursorTheme,
    size: u32,
    loaded: HashMap<(CursorIcon, u32), Picture>,
}

impl Cursors {
    /// Retain the desktop size even when an old login exported XCURSOR_SIZE.
    pub fn new() -> Self {
        let theme = selected_theme();
        let size = preferred_size(
            crate::wallpaper::setting(INTERFACE, "cursor-size").as_deref(),
            std::env::var("XCURSOR_SIZE").ok().as_deref(),
        );
        Cursors {
            theme: xcursor::CursorTheme::load(&theme),
            name: theme,
            paths: search_path(std::env::var_os("XCURSOR_PATH").as_deref()),
            size,
            loaded: HashMap::new(),
        }
    }

    pub fn configure(&self, command: &mut Command) {
        command
            .env("XCURSOR_THEME", &self.name)
            .env("XCURSOR_PATH", &self.paths)
            .env("XCURSOR_SIZE", self.size.to_string());
    }

    pub fn change_theme(&mut self, theme: String) -> bool {
        if theme.is_empty() || theme == self.name {
            return false;
        }
        self.theme = xcursor::CursorTheme::load(&theme);
        self.name = theme;
        self.loaded.clear();
        true
    }

    pub fn resize(&mut self, size: u32) -> bool {
        if self.size == size || !(8..=256).contains(&size) {
            return false;
        }
        self.size = size;
        self.loaded.clear();
        true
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
                        .filter(|image| image.size > 0)
                        .min_by_key(|image| (image.size < size, image.size.abs_diff(size)))?;
                    fit(best, size, scale)
                })
                .unwrap_or_else(|| Picture::new(&arrow(), (ARROW_SIDE, ARROW_SIDE), (1, 1), 1))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_preference_survives_the_previous_package_environment() {
        assert_eq!(preferred_size(Some("52"), Some("30")), 52);
        assert_eq!(preferred_size(Some("30"), None), 30);
        assert_eq!(preferred_size(None, Some("40")), 40);
        assert_eq!(preferred_size(Some("bad"), None), 28);
    }

    #[test]
    fn resizing_drops_only_stale_scale_caches() {
        let mut cursors = Cursors {
            name: "Nodalix".into(),
            paths: search_path(Some("/custom/icons:/usr/share/icons".as_ref())),
            theme: xcursor::CursorTheme::load("Nodalix"),
            size: DEFAULT_SIZE,
            loaded: HashMap::new(),
        };
        assert_eq!(cursors.size, 28);
        for scale in [1, 2] {
            cursors.picture(CursorIcon::Default, scale);
        }
        assert_eq!(cursors.loaded.len(), 2);
        for value in ["7", "257", "-1", "", "28px"] {
            assert_eq!(valid_size(value), None);
        }
        assert!(!cursors.resize(28));
        assert!(!cursors.resize(0));
        assert_eq!(cursors.loaded.len(), 2);
        assert!(cursors.resize(valid_size(" 46 ").unwrap()));
        assert!(cursors.loaded.is_empty());
        assert_eq!(cursors.size, 46);
        let mut command = Command::new("unused");
        cursors.configure(&mut command);
        let values: HashMap<_, _> = command
            .get_envs()
            .filter_map(|(k, v)| Some((k.to_str()?, v?.to_str()?)))
            .collect();
        assert_eq!(values["XCURSOR_THEME"], "Nodalix");
        assert_eq!(values["XCURSOR_SIZE"], "46");
        let paths = values["XCURSOR_PATH"];
        assert!(paths.starts_with("/custom/icons:"));
        assert!(paths.contains("/usr/share/nodalix/cursor-theme"));
        assert_eq!(
            paths
                .split(':')
                .filter(|&p| p == "/usr/share/icons")
                .count(),
            1
        );
        assert!(cursors.change_theme("Custom".into()));
        assert!(!cursors.change_theme("Custom".into()));
    }

    #[test]
    fn pointer_hotspot_tracks_nominal_size_at_high_density() {
        let image = xcursor::parser::Image {
            size: 60,
            width: 60,
            height: 45,
            xhot: 15,
            yhot: 6,
            delay: 0,
            pixels_rgba: vec![255; 60 * 45 * 4],
            pixels_argb: vec![],
        };
        let picture = fit(image.clone(), 56, 2).unwrap();
        assert_eq!(picture.hotspot, Point::from((7.0, 3.0)));
        assert!(
            fit(
                xcursor::parser::Image {
                    size: 0,
                    ..image.clone()
                },
                56,
                2
            )
            .is_none()
        );
        assert!(fit(xcursor::parser::Image { xhot: 60, ..image }, 56, 2).is_none());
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
