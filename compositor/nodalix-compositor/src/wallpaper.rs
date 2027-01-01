// SPDX-License-Identifier: GPL-3.0-or-later
//! The desktop's picture behind everything, and a blurred copy of it for what goes over it.
//! Both are made once, off the main thread; drawing them costs no more than any picture.

mod video;
use std::sync::{Arc, atomic::AtomicBool};
use std::{
    cell::RefCell,
    io::{BufRead, BufReader},
    os::{fd::OwnedFd, unix::net::UnixDatagram},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
};

use image::{ImageReader, Limits, RgbaImage, imageops};
use smithay::{
    backend::{allocator::Fourcc, renderer::element::memory::MemoryRenderBuffer},
    reexports::{
        calloop::{LoopHandle, channel},
        wayland_server::{Client, DisplayHandle, backend::ClientId},
    },
    utils::{Logical, Rectangle, Size, Transform},
};

use crate::State;

/// The blurred copy is this many times narrower; drawn large, that already softens it.
const SHRINK: u32 = 8;
/// Keep small sources soft even when they cover a large output. Cap the
/// kernel for high-resolution backgrounds. This runs only on wallpaper load.
fn blur_radius(image: (u32, u32), screen: (u32, u32)) -> f32 {
    let coverage =
        (image.0 as f32 / screen.0.max(1) as f32).min(image.1 as f32 / screen.1.max(1) as f32);
    let scale = (screen.1 as f32 / 1080.0).sqrt();
    (5.0 * scale * coverage).clamp(1.5, 7.5)
}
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
    pub panel: MemoryRenderBuffer,
    strip: [u8; 160],
}

/// Decoded pixels on their way to the main thread.
struct Loaded {
    sharp: RgbaImage,
    soft: RgbaImage,
    panel: RgbaImage,
    strip: [u8; 160],
}

/// The loader, and the program that says when the desktop's picture changes.
#[derive(Default)]
pub struct Source {
    wanted: Option<mpsc::Sender<(u32, u32)>>,
    watch: Vec<Child>,
    pub paused: Arc<AtomicBool>,
    panel: RefCell<Option<Panel>>,
}

struct Panel {
    writer: UnixDatagram,
    active: Option<ClientId>,
}

/// Keep only the identity the panel actually received. A full nonblocking queue
/// must leave the change pending for the next turn, including a clear on lock.
fn update_focus<T: Eq>(
    last: &mut Option<T>,
    client: Option<T>,
    credentials: impl FnOnce() -> Option<u32>,
    send: impl FnOnce(&[u8]) -> std::io::Result<usize>,
) {
    if *last == client {
        return;
    }
    let pid = client
        .as_ref()
        .and_then(|_| credentials())
        .unwrap_or_default();
    let mut packet = *b"PID\0\0\0\0\0";
    packet[4..].copy_from_slice(&pid.to_le_bytes());
    if let Ok(8) = send(&packet) {
        // Missing credentials clear any stale menu and are retried if still active.
        *last = client.filter(|_| pid != 0);
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        for watch in &mut self.watch {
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

pub(crate) fn setting(schema: &str, key: &str) -> Option<String> {
    let answer = Command::new("gsettings")
        .args(["get", schema, key])
        .output()
        .ok()?;
    let value = String::from_utf8(answer.stdout).ok()?;
    let value = value.trim().trim_matches('\'');
    (answer.status.success() && !value.is_empty()).then(|| value.to_owned())
}

/// Always available, including standalone builds launched without a desktop schema.
/// These are the exact bytes installed by nodalix-wallpapers, not a second artwork.
const PLIEGUE: &[u8] = include_bytes!("../../../packaging/nodalix-wallpapers/nodalix-pliegue.jpg");

#[derive(Debug, PartialEq, Eq)]
enum Choice {
    Disabled,
    BuiltIn,
    File(PathBuf),
}

fn chosen(override_path: Option<PathBuf>, get: impl Fn(&str, &str) -> Option<String>) -> Choice {
    if let Some(path) = override_path {
        return Choice::File(path);
    }
    let background = "org.gnome.desktop.background";
    if get(background, "picture-options").as_deref() == Some("none") {
        return Choice::Disabled;
    }
    let dark = get("org.gnome.desktop.interface", "color-scheme").as_deref() == Some("prefer-dark");
    let file = |key| {
        get(background, key)
            .and_then(|uri| path_of(&uri))
            .filter(|p| p.is_absolute())
    };
    let path = if dark { file("picture-uri-dark") } else { None }.or_else(|| file("picture-uri"));
    path.map_or(Choice::BuiltIn, Choice::File)
}

/// Decode a user file with bounded dimensions on the wallpaper thread.
fn decode(path: &std::path::Path) -> Result<RgbaImage, String> {
    let mut reader = ImageReader::open(path)
        .and_then(ImageReader::with_guessed_format)
        .map_err(|error| error.to_string())?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(LARGEST * 2);
    limits.max_image_height = Some(LARGEST * 2);
    reader.limits(limits);
    reader
        .decode()
        .map(|image| image.to_rgba8())
        .map_err(|error| error.to_string())
}

/// Brightest and darkest blurred pixels in each of 32 columns of the visible
/// top edge. This runs on the wallpaper worker, never in the render loop.
fn panel_strip(image: &RgbaImage, screen: (u32, u32)) -> [u8; 64] {
    let width = i32::try_from(screen.0).unwrap_or(i32::MAX).max(1);
    let height = i32::try_from(screen.1).unwrap_or(i32::MAX).max(1);
    let size = (f64::from(image.width()), f64::from(image.height()));
    let crop = cover(size, (width, height).into());
    let step = crop.size.w / 32.0;
    let top = crop.loc.y.floor() as u32;
    let end = crop.loc.y + crop.size.h * 32.0 / f64::from(height);
    let mut strip = [0; 64];
    for (i, pair) in strip.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        let start = crop.loc.x + i as f64 * step;
        *pair = [255, 0];
        let right = ((start + step).ceil() as u32).min(image.width());
        for x in start.floor() as u32..right {
            for y in top..(end.ceil() as u32).min(image.height()) {
                let [r, g, b, _] = image.get_pixel(x, y).0.map(u32::from);
                // A saturated red or violet is brighter than its channel
                // average suggests. Keep both bounds for choosing the ink.
                let low = (54 * r + 183 * g + 19 * b) / 256;
                let energy = 54 * r * r + 183 * g * g + 19 * b * b;
                let high = (energy as f32 / 256.0).sqrt().round();
                pair[0] = pair[0].min(low as u8);
                pair[1] = pair[1].max(high as u8);
            }
        }
    }
    strip
}

/// Panel protocol v2. Keep the 64 contrast bounds, followed by one RGB
/// average per column. Only sample the already blurred wallpaper, never
/// application pixels. Compute this once on the worker, including on resize.
fn panel_samples(soft: &RgbaImage, panel: &RgbaImage, screen: (u32, u32)) -> [u8; 160] {
    let mut samples = [0; 160];
    samples[..64].copy_from_slice(&panel_strip(soft, screen));
    let width = panel.width().max(1);
    for (column, rgb) in samples[64..].as_chunks_mut::<3>().0.iter_mut().enumerate() {
        let start = column as u32 * width / 32;
        let end = ((column as u32 + 1) * width).div_ceil(32);
        let mut sum = [0u32; 3];
        for x in start..end {
            for y in 0..8 {
                let pixel = panel.get_pixel(x, y);
                for (value, channel) in sum.iter_mut().zip(pixel.0) {
                    *value += u32::from(channel);
                }
            }
        }
        let count = (end - start) * 8;
        *rgb = sum.map(|n| ((n + count / 2) / count) as u8);
    }
    samples
}

/// One premultiplied strip, computed on the wallpaper worker. Separate one-pixel
/// render elements can round to empty source regions on the low-resolution blur.
fn panel_backdrop(soft: &RgbaImage, screen: (u32, u32)) -> RgbaImage {
    let width = screen.0.clamp(1, LARGEST) as i32;
    let height = screen.1.clamp(1, LARGEST) as i32;
    let size = (f64::from(soft.width()), f64::from(soft.height()));
    let crop = cover(size, (width, height).into());
    let left = crop.loc.x.floor() as u32;
    let top = crop.loc.y.floor() as u32;
    let w = (crop.size.w.ceil() as u32).clamp(1, soft.width() - left);
    let span = crop.size.h * 32.0 / f64::from(height);
    let h = (span.ceil() as u32).clamp(1, soft.height() - top);
    let band = imageops::crop_imm(soft, left, top, w, h).to_image();
    let mut image = imageops::resize(&band, w, 32, imageops::FilterType::Lanczos3);
    for (_, y, pixel) in image.enumerate_pixels_mut() {
        let t = (y as f32 / 31.0 - 0.68).max(0.0) / 0.32;
        let fade = 1.0 - t * t * (3.0 - 2.0 * t);
        for channel in &mut pixel.0 {
            *channel = (f32::from(*channel) * fade).round() as u8;
        }
    }
    image
}

fn load(choice: &Choice, screen: (u32, u32)) -> Option<Loaded> {
    let builtin = || {
        image::load_from_memory_with_format(PLIEGUE, image::ImageFormat::Jpeg)
            .map(|image| image.to_rgba8())
            .map_err(|error| error.to_string())
    };
    let whole = match choice {
        Choice::Disabled => return None,
        Choice::BuiltIn => builtin(),
        Choice::File(path) => decode(path).or_else(|error| {
            tracing::warn!(?path, %error, "could not read the wallpaper, using Pliegue");
            builtin()
        }),
    }
    .map_err(|error| tracing::warn!(%error, "could not read Pliegue"))
    .ok()?;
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
        imageops::resize(&whole, w, h, imageops::FilterType::Lanczos3)
    } else {
        whole
    };
    let (w, h) = sharp.dimensions();
    let small = imageops::thumbnail(&sharp, (w / SHRINK).max(1), (h / SHRINK).max(1));
    let soft = imageops::blur(&small, blur_radius((w, h), screen));
    let panel = panel_backdrop(&soft, screen);
    let strip = panel_samples(&soft, &panel, screen);
    Some(Loaded {
        sharp,
        soft,
        panel,
        strip,
    })
}

enum Update {
    Poster(Option<Box<Loaded>>),
    Frame(Arc<video::Frames>),
}

/// Starts loading the wallpaper for a screen of `size` pixels, and keeps watching for another.
pub fn init(state: &mut State, handle: &LoopHandle<'static, State>, size: (u32, u32)) {
    let (ready, receive) = channel::sync_channel::<Update>(1);
    let inserted = handle.insert_source(receive, |event, (), state| match event {
        channel::Event::Msg(Update::Frame(frames)) => {
            let visible = !state.lock.locked
                && !state
                    .wallpaper_source
                    .paused
                    .load(std::sync::atomic::Ordering::Relaxed);
            let destination = state
                .wallpaper
                .as_mut()
                .filter(|_| visible)
                .map(|w| &mut w.sharp);
            if frames.present(destination) {
                state.queue_video_redraw();
            }
        }
        channel::Event::Closed => {}
        channel::Event::Msg(Update::Poster(loaded)) => {
            let old = state.wallpaper.take();
            state.wallpaper = loaded.map(|loaded| Wallpaper {
                sharp: Picture::new(&loaded.sharp),
                soft: Picture::new(&loaded.soft),
                panel: MemoryRenderBuffer::from_slice(
                    loaded.panel.as_raw(),
                    Fourcc::Abgr8888,
                    (loaded.panel.width() as i32, 32),
                    1,
                    Transform::Normal,
                    None,
                ),
                strip: loaded.strip,
            });
            state.previous_wallpaper = old
                .filter(|_| state.wallpaper.is_some() && !state.lock.locked)
                .and_then(|picture| {
                    let since = state.animations.begin(nodalia_theme::motion::PANEL)?;
                    Some((picture, since))
                });
            state.wallpaper_source.publish(state.wallpaper.as_ref());
            state.queue_redraw();
        }
    });
    if let Err(error) = inserted {
        tracing::warn!(%error, "could not wait for the wallpaper");
        return;
    }

    let (wanted, asked) = mpsc::channel::<(u32, u32)>();
    let paused = Arc::new(AtomicBool::new(false));
    let pause = paused.clone();
    let loader = thread::Builder::new()
        .name("wallpaper".into())
        .spawn(move || {
            let mut shown = None;
            let mut player = None;
            let mut size = (0, 0);
            while let Ok(mut next) = asked.recv() {
                // Several changes in a row are loaded once.
                while let Ok(later) = asked.try_recv() {
                    // A settings notification must not discard a pending monitor resize.
                    if later != (0, 0) {
                        next = later;
                    }
                }
                if next != (0, 0) {
                    size = next;
                }
                let choice = chosen(
                    std::env::var_os("NODALIX_WALLPAPER").map(Into::into),
                    setting,
                );
                let path = if choice == Choice::Disabled {
                    None
                } else {
                    video::selected()
                };
                let selection = (choice, path);
                if shown.as_ref() == Some(&selection) && next == (0, 0) {
                    continue;
                }
                drop(player.take());
                let loaded = load(&selection.0, size);
                let visible = loaded.is_some();
                if ready.send(Update::Poster(loaded.map(Box::new))).is_err() {
                    break;
                }
                if visible && let Some(path) = &selection.1 {
                    match video::play(path, size, ready.clone(), pause.clone()) {
                        Ok(next) => player = Some(next),
                        Err(error) => tracing::warn!(%error,"showing wallpaper poster"),
                    }
                }
                shown = Some(selection);
            }
        });
    if let Err(error) = loader {
        tracing::warn!(%error, "could not load the wallpaper");
        return;
    }
    let _ = wanted.send(size);

    // `setpriv` has the kernel end the watcher if the engine is stopped without a goodbye.
    let mut source = Source {
        wanted: Some(wanted.clone()),
        paused,
        watch: Vec::new(),
        panel: RefCell::default(),
    };
    for keys in [
        &["org.gnome.desktop.background"][..],
        &["org.gnome.desktop.interface", "enable-animations"],
        &["org.gnome.shell", "enabled-extensions"],
        &["io.github.jeffshee.hanabi-extension", "video-path"],
        &["os.nodalix.shell.effects", "low-power"],
    ] {
        let watch = Command::new("setpriv")
            .args(["--pdeathsig", "TERM", "--", "gsettings", "monitor"])
            .args(keys)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        if let Ok(mut watch) = watch {
            let changed = wanted.clone();
            if let Some(lines) = watch.stdout.take() {
                thread::spawn(move || {
                    for line in BufReader::new(lines).lines() {
                        if line.is_err() || changed.send((0, 0)).is_err() {
                            break;
                        }
                    }
                });
            }
            source.watch.push(watch);
        }
    }
    state.wallpaper_source = source;
}

impl Source {
    /// Only the adjacent panel receives this anonymous socket. No path, window
    /// contents or screenshot is sent. The compositor must never wait for it.
    pub fn attach(&self, cmd: &mut Command, image: Option<&Wallpaper>) -> std::io::Result<()> {
        let (writer, reader) = UnixDatagram::pair()?;
        writer.set_nonblocking(true)?;
        cmd.stdin(OwnedFd::from(reader));
        cmd.env("NODALIX_PANEL_STRIP", "3");
        self.panel.replace(Some(Panel {
            writer,
            active: None,
        }));
        self.publish(image);
        Ok(())
    }

    /// Only kernel-reported credentials identify the menu owner. Neither window
    /// titles nor application IDs are a trustworthy way to select a D-Bus peer.
    pub fn publish_active(&self, client: Option<Client>, display: &DisplayHandle) {
        if let Some(Panel { writer, active }) = self.panel.borrow_mut().as_mut() {
            update_focus(
                active,
                client.as_ref().map(Client::id),
                || {
                    let pid = client.as_ref()?.get_credentials(display).ok()?.pid;
                    u32::try_from(pid).ok()
                },
                |packet| writer.send(packet),
            );
        }
    }

    fn publish(&self, current: Option<&Wallpaper>) {
        if let Some(Panel { writer, .. }) = self.panel.borrow().as_ref() {
            let samples = current.map_or_else(
                || {
                    // Match render::BACKGROUND when the wallpaper is disabled.
                    let mut solid = [0; 160];
                    let [r, g, b, _] = crate::render::BACKGROUND.map(|v| (v * 255.0).round() as u8);
                    solid[64..].as_chunks_mut::<3>().0.fill([r, g, b]);
                    solid
                },
                |picture| picture.strip,
            );
            if let Err(error) = writer.send(&samples) {
                tracing::debug!(%error, "panel unavailable");
            }
        }
    }

    /// Loads it again for screens of another size.
    pub fn resize(&self, size: (u32, u32)) {
        if let Some(wanted) = &self.wanted {
            let _ = wanted.send(size);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn blur_cost_is_bounded_across_screen_and_image_sizes() {
        assert_eq!(super::blur_radius((1920, 1080), (1920, 1080)), 5.0);
        assert_eq!(super::blur_radius((0, 0), (0, 0)), 1.5);
        assert_eq!(super::blur_radius((8192, 8192), (640, 480)), 7.5);
        assert!(super::blur_radius((3840, 2160), (3840, 2160)) > 5.0);
    }

    use super::*;

    #[test]
    fn focus_packets_retry_after_backpressure_and_clear_on_loss_of_focus() {
        let mut active = None;
        let credentials = || Some(0x0123_4567);
        update_focus(&mut active, Some(1), credentials, |_| {
            Err(std::io::ErrorKind::WouldBlock.into())
        });
        assert_eq!(active, None);
        update_focus(&mut active, Some(1), credentials, |packet| {
            assert_eq!(packet, b"PID\0\x67\x45\x23\x01");
            Ok(packet.len())
        });
        assert_eq!(active, Some(1));
        update_focus(&mut active, Some(1), || unreachable!(), |_| unreachable!());
        update_focus(
            &mut active,
            None,
            || unreachable!(),
            |packet| {
                assert_eq!(packet, b"PID\0\0\0\0\0");
                Ok(packet.len())
            },
        );
        assert_eq!(active, None);
        active = Some(2);
        update_focus(
            &mut active,
            Some(3),
            || None,
            |packet| {
                assert_eq!(packet, b"PID\0\0\0\0\0");
                Ok(packet.len())
            },
        );
        assert_eq!(active, None);
    }

    #[test]
    fn panel_uses_the_cropped_top_edge_and_handles_tiny_pictures() {
        let mut image = RgbaImage::from_pixel(128, 64, image::Rgba([255; 4]));
        for y in 0..8 {
            for x in 32..96 {
                image.put_pixel(x, y, image::Rgba([45, 45, 45, 255]));
            }
        }
        assert_eq!(panel_strip(&image, (512, 512)), [45; 64]);
        assert_eq!(panel_strip(&image, (1024, 512))[0], 255);
        let one = RgbaImage::from_pixel(1, 1, image::Rgba([255; 4]));
        assert_eq!(panel_strip(&one, (0, 0)), [255; 64]);
        let pink = RgbaImage::from_pixel(1, 1, image::Rgba([255, 0, 255, 255]));
        let values = panel_strip(&pink, (960, 540));
        assert!(values[0] < 80 && values[1] > 130);
    }

    #[test]
    fn panel_samples_retain_contrast_bounds_and_average_only_the_visible_edge() {
        for w in [1, 7, 32, 63, 512] {
            let image = RgbaImage::from_pixel(w, 84, image::Rgba([90, 110, 150, 255]));
            let size = (w, 84);
            let band = panel_backdrop(&image, size);
            let packet = panel_samples(&image, &band, size);
            assert_eq!(packet[..64], panel_strip(&image, size));
            assert!(
                packet[64..]
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .all(|&c| c == [90, 110, 150])
            );
        }
        let image = RgbaImage::from_fn(64, 40, |x, y| {
            image::Rgba([x as u8 * 2, if y < 8 { 50 } else { 190 }, 77, 255])
        });
        let band = panel_backdrop(&image, (64, 40));
        let packet = panel_samples(&image, &band, (64, 40));
        assert_eq!(&packet[64..67], &[1, 50, 77]);
        assert_eq!(&packet[157..], &[125, 50, 77]);
    }

    #[test]
    fn panel_is_a_continuous_strip_that_fades_to_clear() {
        let image = RgbaImage::from_pixel(120, 84, image::Rgba([90, 110, 150, 255]));
        for size in [(0, 0), (1440, 900), (3840, 2160), (900, 1600)] {
            let band = panel_backdrop(&image, size);
            assert_eq!(band.height(), 32);
            assert_eq!(band.get_pixel(0, 21).0, [90, 110, 150, 255]);
            assert_eq!(band.get_pixel(0, 31).0, [0; 4]);
            for y in 1..32 {
                assert!(band.get_pixel(0, y)[3] <= band.get_pixel(0, y - 1)[3]);
            }
        }
    }

    #[test]
    fn pliegue_is_the_default_without_a_desktop_service() {
        assert_eq!(chosen(None, |_, _| None), Choice::BuiltIn);
        let source =
            ImageReader::with_format(std::io::Cursor::new(PLIEGUE), image::ImageFormat::Jpeg);
        assert_eq!(source.into_dimensions().unwrap(), (3840, 2160));
        let frame = load(&Choice::BuiltIn, (640, 360)).unwrap();
        assert_eq!(frame.sharp.dimensions(), (640, 360));
        assert_eq!(frame.soft.dimensions(), (80, 45));
        let missing = Choice::File(PathBuf::from("/nonexistent/nodalix-missing-test.jpg"));
        let fallback = load(&missing, (640, 360)).unwrap();
        assert_eq!(frame.sharp, fallback.sharp);
        assert_eq!(frame.soft, fallback.soft);
    }

    #[test]
    fn keep_explicit_backgrounds_and_the_no_picture_option() {
        let custom = |_: &str, key: &str| match key {
            "picture-uri" => Some("file:///home/a/Light%20Scene.jpg".into()),
            "picture-uri-dark" => Some("file:///home/a/Dark.jpg".into()),
            _ => None,
        };
        let light = Choice::File("/home/a/Light Scene.jpg".into());
        assert_eq!(chosen(None, custom), light);
        let dark = |schema: &str, key: &str| {
            if key == "color-scheme" {
                Some("prefer-dark".into())
            } else {
                custom(schema, key)
            }
        };
        assert_eq!(chosen(None, dark), Choice::File("/home/a/Dark.jpg".into()));
        assert_eq!(
            chosen(None, |schema, key| if key == "picture-uri-dark" {
                None
            } else {
                dark(schema, key)
            }),
            light
        );
        let off = |_: &str, _: &str| Some("none".to_owned());
        assert_eq!(chosen(None, off), Choice::Disabled);
        assert!(load(&Choice::Disabled, (1, 1)).is_none());
        let path = PathBuf::from("/tmp/custom.jpg");
        assert_eq!(chosen(Some(path.clone()), off), Choice::File(path));
    }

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
