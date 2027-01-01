//! The icons of the desktop's icon theme as textures for Nodalia UI. They are found and decoded
//! on a thread of their own, once each, so a list of applications never waits for them.

mod theme;

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};

use gio::prelude::SettingsExt;
use nodalix_accent::{icons, Tone};
use std::path::Path;

use egui::{pos2, Color32, ColorImage, Context, Rect, TextureHandle, TextureOptions, Ui};

pub use theme::{chosen, roots, Lookup};

/// An icon asked for: its name or file, and the size in pixels.
type Key = (String, u32);

enum Slot {
    Asked,
    Ready(TextureHandle),
    Missing,
}

// A generation separates UI textures, pending decodes and cached misses.
// Only independent files survive a change. Style previews are also tinted.
fn independent(name: &str) -> bool {
    theme::is_path(name) && !icons::themed(Path::new(name))
}
type Request = (usize, Key);
type Reply = (Request, Option<ColorImage>);

pub struct Icons {
    slots: HashMap<Key, Slot>,
    ask: mpsc::Sender<Option<Request>>,
    heard: mpsc::Receiver<Reply>,
    context: glib::MainContext,
    generation: Arc<AtomicUsize>,
    displayed: usize,
}

impl Drop for Icons {
    fn drop(&mut self) {
        let _ = self.ask.send(None);
        self.context.wakeup();
    }
}

fn watch(settings: &gio::Settings, generation: Arc<AtomicUsize>, ctx: Context) {
    for key in [
        "icon-theme",
        "accent-color",
        "color-scheme",
        icons::COLOR,
        icons::MODE,
    ] {
        if !settings.settings_schema().is_some_and(|s| s.has_key(key)) {
            continue;
        }
        let generation = generation.clone();
        let ctx = ctx.clone();
        settings.connect_changed(Some(key), move |_, _| {
            generation.fetch_add(1, Ordering::Release);
            ctx.request_repaint();
        });
        // GSettings only promises notifications for keys read after connecting.
        let _ = settings.string(key);
    }
}

fn string(settings: Option<&gio::Settings>, key: &str) -> Option<glib::GString> {
    let settings = settings?;
    settings
        .settings_schema()?
        .has_key(key)
        .then(|| settings.string(key))
}

fn icon_style(
    desktop: Option<&gio::Settings>,
    preferences: Option<&gio::Settings>,
) -> icons::Style {
    let mut style = icons::Style {
        tone: string(desktop, "accent-color")
            .as_deref()
            .and_then(Tone::from_key)
            .unwrap_or_default(),
        desktop_dark: string(desktop, "color-scheme").as_deref() == Some("prefer-dark"),
        ..icons::Style::default()
    };
    for key in [icons::COLOR, icons::MODE] {
        if let Some(value) = string(preferences, key) {
            style.update(key, &value);
        }
    }
    style
}

fn worker(
    ctx: Context,
    context: &glib::MainContext,
    generation: Arc<AtomicUsize>,
    jobs: mpsc::Receiver<Option<Request>>,
    tell: mpsc::Sender<Reply>,
) {
    let settings = theme::settings();
    let preferences = gio::SettingsSchemaSource::default()
        .and_then(|source| source.lookup(icons::SCHEMA, true))
        .map(|schema| gio::Settings::new_full(&schema, gio::SettingsBackend::NONE, None));
    for settings in settings.iter().chain(&preferences) {
        watch(settings, generation.clone(), ctx.clone());
    }
    let mut lookup = None;
    let mut indexed = usize::MAX;
    let mut style = icons::Style::default();
    loop {
        // Both a GSettings signal and a new request wake the same thread.
        // Dispatch changes even while a long list of icons is being decoded.
        let request = match jobs.try_recv() {
            Ok(Some(request)) => request,
            Ok(None) | Err(mpsc::TryRecvError::Disconnected) => return,
            Err(mpsc::TryRecvError::Empty) => {
                context.iteration(true);
                continue;
            }
        };
        context.iteration(false);
        let (version, (name, size)) = &request;
        let revision = generation.load(Ordering::Acquire);
        if *version != revision && !independent(name) {
            continue;
        }
        if indexed != revision {
            lookup = None;
            indexed = revision;
            style = icon_style(settings.as_ref(), preferences.as_ref());
        }
        let image = if theme::is_path(name) {
            load(Path::new(name), *size, style)
        } else {
            let theme = lookup.get_or_insert_with(|| {
                let roots = roots();
                Lookup::new(&theme::name(settings.as_ref(), &roots), roots)
            });
            theme
                .find(name, *size)
                .and_then(|path| load(&path, *size, style))
        };
        if tell.send((request, image)).is_err() {
            return;
        }
        ctx.request_repaint();
    }
}

impl Icons {
    /// Icons of the theme chosen for the desktop.
    pub fn new(ctx: Context) -> Self {
        let (ask, jobs) = mpsc::channel();
        let (tell, heard) = mpsc::channel();
        let context = glib::MainContext::new();
        let generation = Arc::new(AtomicUsize::new(0));
        let run = context.clone();
        let revision = generation.clone();
        std::thread::spawn(move || {
            if let Err(error) = run.with_thread_default(|| worker(ctx, &run, revision, jobs, tell))
            {
                eprintln!("Icon loader: {error}");
            }
        });
        Self {
            slots: HashMap::new(),
            ask,
            heard,
            context,
            generation,
            displayed: 0,
        }
    }

    fn receive(&mut self, ctx: &Context) {
        let current = self.generation.load(Ordering::Acquire);
        if self.displayed != current {
            self.slots.retain(|(name, _), _| independent(name));
            self.displayed = current;
        }
        while let Ok(((version, key), image)) = self.heard.try_recv() {
            if version != current && !independent(&key.0) {
                continue;
            }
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
    }

    /// The icon called `name` (or in the file `name`) at `size` points; `None` until it is read,
    /// and for good when there is none.
    pub fn get(&mut self, ctx: &Context, name: &str, size: f32) -> Option<&TextureHandle> {
        self.receive(ctx);
        let pixels = (size * ctx.pixels_per_point()).round().clamp(1.0, 1024.0) as u32;
        let key = (name.to_string(), pixels);
        if !self.slots.contains_key(&key) {
            // With the thread gone there is nothing to wait for.
            let asked = self.ask.send(Some((self.displayed, key.clone()))).is_ok();
            self.context.wakeup();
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

fn load(path: &Path, size: u32, style: icons::Style) -> Option<ColorImage> {
    let side = i32::try_from(size).ok()?;
    let pixbuf = if icons::themed(path) {
        let mut bytes = std::fs::read(path).ok()?;
        icons::apply(path, &mut bytes, style);
        let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from_owned(bytes));
        gdk_pixbuf::Pixbuf::from_stream_at_scale(&stream, side, side, true, gio::Cancellable::NONE)
            .ok()?
    } else {
        gdk_pixbuf::Pixbuf::from_file_at_size(path, side, side).ok()?
    };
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
    fn changes_arrive_without_changing_the_desktop() {
        let run = glib::MainContext::new();
        run.with_thread_default(|| {
            let schema = gio::SettingsSchemaSource::default()
                .and_then(|s| s.lookup("org.gnome.desktop.interface", true))
                .expect("desktop settings schema");
            let backend = gio::memory_settings_backend_new();
            let settings = gio::Settings::new_full(&schema, Some(&backend), None);
            settings.set_string("icon-theme", "Nodalix-Icons").unwrap();
            let generation = Arc::new(AtomicUsize::new(0));
            watch(&settings, generation.clone(), Context::default());
            settings
                .set_string("icon-theme", "Nodalix-Icons-Flat")
                .unwrap();
            while run.iteration(false) {}
            assert_eq!(generation.load(Ordering::Acquire), 1);
            assert_eq!(theme::name(Some(&settings), &[]), "Nodalix-Icons-Flat");
            assert_eq!(theme::name(None, &[]), "hicolor");
            if schema.has_key("accent-color") {
                let key = if settings.string("accent-color") == "red" {
                    "purple"
                } else {
                    "red"
                };
                settings.set_string("accent-color", key).unwrap();
                while run.iteration(false) {}
                assert_eq!(generation.load(Ordering::Acquire), 2);
            }
            settings.set_string("icon-theme", "Custom").unwrap();
            assert_eq!(theme::name(Some(&settings), &[]), "Custom");
        })
        .unwrap();
    }

    #[test]
    fn switching_styles_discards_old_replies_and_misses_but_keeps_both_previews() {
        let ctx = Context::default();
        let (ask, jobs) = mpsc::channel();
        let (tell, heard) = mpsc::channel();
        let mut icons = Icons {
            slots: HashMap::new(),
            ask,
            heard,
            context: glib::MainContext::new(),
            generation: Arc::new(AtomicUsize::new(0)),
            displayed: 0,
        };
        assert!(independent("/home/me/icons/personal.svg"));
        assert!(!independent(
            "/icons/Nodalix-Icons-Flat/apps/scalable/os.nodalix.Notes.svg"
        ));
        let key = ("os.nodalix.Weather".to_string(), 32);
        let preview = ("/icons/flat/icon.svg".to_string(), 48);
        let missed = ("no-longer-missing".to_string(), 32);
        assert!(icons.get(&ctx, &key.0, 32.0).is_none());
        assert_eq!(jobs.try_recv().unwrap(), Some((0, key.clone())));
        icons.slots.insert(missed.clone(), Slot::Missing);
        icons
            .slots
            .insert(("/icons/glass/icon.svg".into(), 48), Slot::Asked);
        icons.generation.store(2, Ordering::Release);
        tell.send(((0, key.clone()), None)).unwrap();
        tell.send(((1, preview.clone()), None)).unwrap();
        assert!(icons.get(&ctx, &key.0, 32.0).is_none());
        assert_eq!(jobs.try_recv().unwrap(), Some((2, key.clone())));
        assert!(!icons.slots.contains_key(&missed));
        assert!(matches!(icons.slots.get(&preview), Some(Slot::Missing)));
        assert_eq!(icons.slots.len(), 3);
        tell.send(((1, key.clone()), None)).unwrap();
        icons.receive(&ctx);
        assert!(matches!(icons.slots.get(&key), Some(Slot::Asked)));
        drop(icons);
        assert_eq!(jobs.try_recv().unwrap(), None);
    }

    #[test]
    fn the_worker_wakes_for_an_icon_and_stops_when_the_window_closes() {
        let (ask, jobs) = mpsc::channel();
        let (tell, heard) = mpsc::channel();
        let run = glib::MainContext::new();
        let context = run.clone();
        let handle = std::thread::spawn(move || {
            run.with_thread_default(|| {
                worker(
                    Context::default(),
                    &run,
                    Arc::new(AtomicUsize::new(0)),
                    jobs,
                    tell,
                )
            })
            .unwrap();
        });
        let wait = std::time::Duration::from_secs(5);
        for i in 0..12 {
            let key = (format!("/nonexistent/nodalix-{i}.png"), 24);
            ask.send(Some((0, key.clone()))).unwrap();
            context.wakeup();
            let (request, result) = heard.recv_timeout(wait).unwrap();
            assert_eq!(request, (0, key));
            assert!(result.is_none());
        }
        ask.send(None).unwrap();
        context.wakeup();
        assert!(matches!(
            heard.recv_timeout(wait),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
        handle.join().unwrap();
    }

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
