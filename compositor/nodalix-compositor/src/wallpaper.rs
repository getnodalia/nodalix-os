// SPDX-License-Identifier: GPL-3.0-or-later
//! The desktop's picture behind everything, and a blurred copy of it for what goes over it.
//! Both are made once, off the main thread; drawing them costs no more than any picture.

use std::{
    io::{BufRead, BufReader},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
};

use image::{ImageReader, Limits, RgbaImage, imageops};
use smithay::{
    backend::{allocator::Fourcc, renderer::element::memory::MemoryRenderBuffer},
    reexports::calloop::{LoopHandle, channel},
    utils::{Logical, Rectangle, Size, Transform},
};

use crate::State;

/// The blurred copy is this many times narrower; drawn large, that already softens it.
const SHRINK: u32 = 8;
/// Then blurred, in pixels of the small copy.
const BLUR: f32 = 5.0;
/// No picture is kept larger than this on its longer side.
const LARGEST: u32 = 8192;

/// A picture ready to draw.
pub struct Picture {
    pub buffer: MemoryRenderBuffer,
    pub size: (f64, f64),
}

pub struct Wallpaper {
    pub sharp: Picture,
    pub soft: Picture,
}

/// Decoded pixels on their way to the main thread.
struct Loaded {
    sharp: RgbaImage,
    soft: RgbaImage,
}

/// The loader, and the program that says when the desktop's picture changes.
#[derive(Default)]
pub struct Source {
    wanted: Option<mpsc::Sender<(u32, u32)>>,
    watch: Option<Child>,
}

impl Drop for Source {
    fn drop(&mut self) {
        if let Some(watch) = &mut self.watch {
            let _ = watch.kill();
            let _ = watch.wait();
        }
    }
}

impl Picture {
    fn new(image: &RgbaImage) -> Self {
        let (width, height) = image.dimensions();
        let side = |value: u32| i32::try_from(value).unwrap_or(i32::MAX);
        let size = (side(width), side(height));
        Picture {
            buffer: MemoryRenderBuffer::from_slice(
                image.as_raw(),
                Fourcc::Abgr8888,
                size,
                1,
                Transform::Normal,
                Some(vec![Rectangle::from_size(size.into())]),
            ),
            size: (f64::from(width), f64::from(height)),
        }
    }
}

/// The part of a picture that fills a screen of a shape, cut evenly from its middle.
pub fn cover(picture: (f64, f64), screen: Size<i32, Logical>) -> Rectangle<f64, Logical> {
    let (width, height) = (f64::from(screen.w.max(1)), f64::from(screen.h.max(1)));
    let scale = (width / picture.0.max(1.0)).max(height / picture.1.max(1.0));
    let (w, h) = (width / scale, height / scale);
    Rectangle::new(
        ((picture.0 - w) / 2.0, (picture.1 - h) / 2.0).into(),
        (w, h).into(),
    )
}

/// The part of that which lies behind one region of the screen.
pub fn behind(
    whole: Rectangle<f64, Logical>,
    screen: Size<i32, Logical>,
    region: Rectangle<i32, Logical>,
) -> Rectangle<f64, Logical> {
    let across = whole.size.w / f64::from(screen.w.max(1));
    let down = whole.size.h / f64::from(screen.h.max(1));
    Rectangle::new(
        (
            whole.loc.x + f64::from(region.loc.x) * across,
            whole.loc.y + f64::from(region.loc.y) * down,
        )
            .into(),
        (
            f64::from(region.size.w) * across,
            f64::from(region.size.h) * down,
        )
            .into(),
    )
}

/// The file a `file://` address names.
fn path_of(uri: &str) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;

    let escaped = uri.strip_prefix("file://")?.as_bytes();
    let mut bytes = Vec::with_capacity(escaped.len());
    let mut i = 0;
    while i < escaped.len() {
        let hex = (escaped[i] == b'%')
            .then(|| escaped.get(i + 1..i + 3))
            .flatten()
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        match hex {
            Some(byte) => {
                bytes.push(byte);
                i += 3;
            }
            None => {
                bytes.push(escaped[i]);
                i += 1;
            }
        }
    }
    Some(std::ffi::OsString::from_vec(bytes).into())
}

fn setting(schema: &str, key: &str) -> Option<String> {
    let answer = Command::new("gsettings")
        .args(["get", schema, key])
        .output()
        .ok()?;
    let value = String::from_utf8(answer.stdout).ok()?;
    let value = value.trim().trim_matches('\'');
    (answer.status.success() && !value.is_empty()).then(|| value.to_owned())
}

/// `NODALIX_WALLPAPER`, or else what the desktop has set for its light or dark.
fn chosen() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("NODALIX_WALLPAPER") {
        return Some(path.into());
    }
    let background = "org.gnome.desktop.background";
    if setting(background, "picture-options").as_deref() == Some("none") {
        return None;
    }
    let dark =
        setting("org.gnome.desktop.interface", "color-scheme").as_deref() == Some("prefer-dark");
    let key = if dark {
        "picture-uri-dark"
    } else {
        "picture-uri"
    };
    path_of(&setting(background, key)?)
}

/// Reads a picture, no larger than it takes to fill `screen`, and its blurred copy.
fn read(path: &std::path::Path, screen: (u32, u32)) -> Result<(RgbaImage, RgbaImage), String> {
    let mut reader = ImageReader::open(path)
        .and_then(ImageReader::with_guessed_format)
        .map_err(|error| error.to_string())?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(LARGEST * 2);
    limits.max_image_height = Some(LARGEST * 2);
    reader.limits(limits);
    let whole = reader
        .decode()
        .map_err(|error| error.to_string())?
        .to_rgba8();

    let (width, height) = whole.dimensions();
    let fill = (f64::from(screen.0) / f64::from(width.max(1)))
        .max(f64::from(screen.1) / f64::from(height.max(1)))
        .min(f64::from(LARGEST) / f64::from(width.max(height).max(1)));
    let shrunk = |scale: f64| {
        (
            ((f64::from(width) * scale).round() as u32).max(1),
            ((f64::from(height) * scale).round() as u32).max(1),
        )
    };
    let sharp = if fill < 1.0 {
        let (w, h) = shrunk(fill);
        imageops::resize(&whole, w, h, imageops::FilterType::Triangle)
    } else {
        whole
    };
    let (w, h) = sharp.dimensions();
    let small = imageops::thumbnail(&sharp, (w / SHRINK).max(1), (h / SHRINK).max(1));
    let soft = imageops::blur(&small, BLUR);
    Ok((sharp, soft))
}

/// Starts loading the wallpaper for a screen of `size` pixels, and keeps watching for another.
pub fn init(state: &mut State, handle: &LoopHandle<'static, State>, size: (u32, u32)) {
    let (ready, receive) = channel::channel::<Option<Loaded>>();
    let inserted = handle.insert_source(receive, |event, (), state| {
        if let channel::Event::Msg(loaded) = event {
            state.wallpaper = loaded.map(|loaded| Wallpaper {
                sharp: Picture::new(&loaded.sharp),
                soft: Picture::new(&loaded.soft),
            });
            state.queue_redraw();
        }
    });
    if let Err(error) = inserted {
        tracing::warn!(%error, "could not wait for the wallpaper");
        return;
    }

    let (wanted, asked) = mpsc::channel::<(u32, u32)>();
    let loader = thread::Builder::new()
        .name("wallpaper".into())
        .spawn(move || {
            let mut shown = None;
            let mut size = (0, 0);
            while let Ok(mut next) = asked.recv() {
                // Several changes in a row are loaded once.
                while let Ok(later) = asked.try_recv() {
                    next = later;
                }
                if next != (0, 0) {
                    size = next;
                }
                let path = chosen();
                if path == shown && next == (0, 0) {
                    continue;
                }
                let loaded = path.as_deref().and_then(|path| {
                    read(path, size)
                        .map(|(sharp, soft)| Loaded { sharp, soft })
                        .map_err(|error| {
                            tracing::warn!(?path, %error, "could not read the wallpaper");
                        })
                        .ok()
                });
                shown = path;
                if ready.send(loaded).is_err() {
                    break;
                }
            }
        });
    if let Err(error) = loader {
        tracing::warn!(%error, "could not load the wallpaper");
        return;
    }
    let _ = wanted.send(size);

    // `setpriv` has the kernel end the watcher if the engine is stopped without a goodbye.
    let watched = ["gsettings", "monitor", "org.gnome.desktop.background"];
    let watch = Command::new("setpriv")
        .args(["--pdeathsig", "TERM", "--"])
        .args(watched)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .or_else(|_| {
            Command::new(watched[0])
                .args(&watched[1..])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
        });
    let mut source = Source {
        wanted: Some(wanted.clone()),
        watch: None,
    };
    if let Ok(mut watch) = watch {
        if let Some(lines) = watch.stdout.take() {
            let spawned = thread::Builder::new()
                .name("wallpaper-watch".into())
                .spawn(move || {
                    for line in BufReader::new(lines).lines() {
                        if line.is_err() || wanted.send((0, 0)).is_err() {
                            break;
                        }
                    }
                });
            if let Err(error) = spawned {
                tracing::warn!(%error, "could not watch the wallpaper");
            }
        }
        source.watch = Some(watch);
    }
    state.wallpaper_source = source;
}

impl Source {
    /// Loads it again for screens of another size.
    pub fn resize(&self, size: (u32, u32)) {
        if let Some(wanted) = &self.wanted {
            let _ = wanted.send(size);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wide_picture_loses_its_sides() {
        let part = cover((3000.0, 1000.0), (1920, 1080).into());
        assert!((part.size.h - 1000.0).abs() < 0.001);
        assert!((part.size.w - 1777.77).abs() < 0.1);
        assert!((part.loc.x - 611.11).abs() < 0.1);
    }

    #[test]
    fn what_is_behind_a_bar_is_the_top_of_the_picture() {
        let screen = (1920, 1080).into();
        let whole = cover((960.0, 540.0), screen);
        let part = behind(
            whole,
            screen,
            Rectangle::new((0, 0).into(), (1920, 32).into()),
        );
        assert_eq!((part.loc.x, part.loc.y), (0.0, 0.0));
        assert_eq!((part.size.w, part.size.h), (960.0, 16.0));
    }

    #[test]
    fn an_address_with_spaces_is_a_file() {
        assert_eq!(
            path_of("file:///home/a/My%20photo%C3%B1.jpg"),
            Some("/home/a/My photo\u{f1}.jpg".into())
        );
        assert_eq!(path_of("http://example.org/a.jpg"), None);
        assert_eq!(path_of("file:///odd%zz"), Some("/odd%zz".into()));
    }
}
