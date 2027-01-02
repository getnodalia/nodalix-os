// SPDX-License-Identifier: GPL-3.0-or-later
//! The panel, quick settings and OSD share the symbolic artwork shipped with Nodalix.
//! Both the glass and flat themes use this same set. No application-icon fallback.

use std::{borrow::Cow, collections::HashMap};

use egui::{
    Align2, ColorImage, Context, FontId, Id, Rect, TextureHandle, TextureOptions, Ui, Vec2,
};
use nodalia_theme::{Palette, Rgba, for_egui::color};

use crate::{apps, icons};

const SIDE: u32 = 64;

/// Only names from this module can become paths. The short label is for a
/// recovery session or a development machine without the installed icon package.
#[derive(Debug, PartialEq, Eq)]
pub struct Symbol(Cow<'static, str>, &'static str);

const fn symbol(name: &'static str, label: &'static str) -> Symbol {
    Symbol(Cow::Borrowed(name), label)
}

pub const SOUND: Symbol = symbol("status/audio-volume-medium", "Vol");
pub const WIRED: Symbol = symbol("devices/network-wired", "LAN");
pub const OFFLINE: Symbol = symbol("status/network-offline", "Sin");
pub const WIRELESS: Symbol = symbol("status/network-wireless-connected", "Wi-Fi");
pub const DISCONNECTED: Symbol = symbol("status/network-wireless-offline", "Wi-Fi");
pub const WIFI_OFF: Symbol = symbol("status/network-wireless-disabled", "Wi-Fi");
pub const BLUETOOTH: Symbol = symbol("status/bluetooth-active", "BT");
pub const BLUETOOTH_OFF: Symbol = symbol("status/bluetooth-disabled", "BT");
pub const BELL: Symbol = symbol("legacy/preferences-system-notifications", "!");
pub const PLAY: Symbol = symbol("actions/media-playback-start", "▶");
pub const PAUSE: Symbol = symbol("actions/media-playback-pause", "II");
pub const PREVIOUS: Symbol = symbol("actions/media-skip-backward", "‹");
pub const NEXT: Symbol = symbol("actions/media-skip-forward", "›");
pub const QUIET: Symbol = symbol("status/notifications-disabled", "DND");
pub const DARK: Symbol = symbol("status/night-light", "Luna");
pub const BRIGHTNESS: Symbol = symbol("status/display-brightness", "Sol");
pub const SETTINGS: Symbol = symbol("categories/preferences-system", "Ajust.");
pub const CHAT: Symbol = symbol("actions/chat-message-new", "?");
pub const DOCUMENT: Symbol = symbol("mimetypes/text-x-generic", "Doc");
pub const SEARCH: Symbol = symbol("actions/system-search", "↗");
pub const SHARE: Symbol = symbol("actions/send-to", "Enviar");
pub const POWER: Symbol = symbol("actions/system-shutdown", "Apag.");
pub const MORE: Symbol = symbol("ui/pan-end", "›");
pub const EXPANDED: Symbol = symbol("ui/pan-down", "⌄");

/// A short description and a packaged symbol for search results. The
/// extension is for display only. Opening a document still goes through XDG.
pub fn file_kind(path: &std::path::Path) -> (&'static str, Symbol) {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    match ext.to_ascii_lowercase().as_str() {
        "pdf" => ("PDF", symbol("mimetypes/x-office-document", "PDF")),
        "doc" | "docx" | "odt" | "rtf" => {
            ("Documento", symbol("mimetypes/x-office-document", "Doc"))
        }
        "csv" | "ods" | "xls" | "xlsx" => (
            "Hoja de cálculo",
            symbol("mimetypes/x-office-spreadsheet", "Tab"),
        ),
        "odp" | "ppt" | "pptx" => (
            "Presentación",
            symbol("mimetypes/x-office-presentation", "Pres"),
        ),
        "step" | "stp" | "stl" | "obj" | "3mf" | "glb" | "gltf" => {
            ("Modelo 3D", symbol("mimetypes/x-office-drawing", "3D"))
        }
        "dwg" | "dxf" | "svg" => ("Dibujo", symbol("mimetypes/x-office-drawing", "Vec")),
        "avif" | "gif" | "jpg" | "jpeg" | "png" | "tiff" | "webp" | "heic" => {
            ("Imagen", symbol("mimetypes/image-x-generic", "Img"))
        }
        "aac" | "flac" | "m4a" | "mp3" | "ogg" | "wav" => {
            ("Audio", symbol("mimetypes/audio-x-generic", "Aud"))
        }
        "mp4" | "mkv" | "mov" | "webm" | "avi" => {
            ("Vídeo", symbol("mimetypes/video-x-generic", "Vídeo"))
        }
        "7z" | "gz" | "rar" | "tar" | "xz" | "zip" | "zst" => {
            ("Comprimido", symbol("mimetypes/package-x-generic", "Zip"))
        }
        _ => ("Archivo", DOCUMENT),
    }
}

/// A small keyboard with a space bar and three light rays, at logical size.
pub fn keyboard(ui: &Ui, area: Rect, ink: Rgba) {
    let painter = ui.painter();
    let ink = color(ink);
    let at = |x, y| area.center() + egui::vec2(x, y);
    let stroke = egui::Stroke::new(1.5, ink);
    painter.rect_stroke(
        Rect::from_min_max(at(-11.0, -4.5), at(11.0, 9.0)),
        3.0,
        stroke,
        egui::StrokeKind::Inside,
    );
    for x in [-7.0, -3.5, 0.0, 3.5, 7.0] {
        for y in [-0.5, 2.5] {
            painter.circle_filled(at(x, y), 0.9, ink);
        }
    }
    painter.line_segment([at(-4.5, 5.5), at(4.5, 5.5)], stroke);
    for i in [-1.0, 0.0, 1.0] {
        painter.line_segment([at(4.0 * i, -7.0), at(5.5 * i, -10.0)], stroke);
    }
}

pub fn profile(name: &str) -> Symbol {
    match name {
        "power-saver" => symbol("status/power-profile-power-saver", "Eco"),
        "performance" => symbol("status/power-profile-performance", "Máx"),
        _ => symbol("status/power-profile-balanced", "Eq"),
    }
}

pub fn wifi(strength: u8) -> Symbol {
    match strength {
        0 => symbol("status/network-wireless-signal-none", "0"),
        1..=25 => symbol("status/network-wireless-signal-weak", "1"),
        26..=50 => symbol("status/network-wireless-signal-ok", "2"),
        51..=75 => symbol("status/network-wireless-signal-good", "3"),
        _ => symbol("status/network-wireless-signal-excellent", "4"),
    }
}

pub fn speaker(percent: u8, muted: bool) -> Symbol {
    match percent {
        _ if muted || percent == 0 => symbol("status/audio-volume-muted", "Sil."),
        1..=33 => symbol("status/audio-volume-low", "Vol"),
        34..=66 => SOUND,
        67..=100 => symbol("status/audio-volume-high", "Vol"),
        _ => symbol("status/audio-volume-overamplified", "Vol+"),
    }
}

pub fn microphone(percent: u8, muted: bool) -> Symbol {
    match percent {
        _ if muted => symbol("status/microphone-sensitivity-muted", "Sil."),
        0..=33 => symbol("status/microphone-sensitivity-low", "Mic"),
        34..=66 => symbol("status/microphone-sensitivity-medium", "Mic"),
        _ => symbol("status/microphone-sensitivity-high", "Mic"),
    }
}

pub fn percent(level: f32) -> u8 {
    (level * 100.0).round() as u8
}

fn battery_symbol(percent: u8, charging: bool) -> Symbol {
    // The full battery has a separate name. Never announce full at 99%.
    let level = percent.min(100) / 10 * 10;
    let suffix = match (charging, level) {
        (false, _) => "",
        (true, 100) => "-charged",
        (true, _) => "-charging",
    };
    Symbol(
        format!("status/battery-level-{level}{suffix}").into(),
        if charging { "+" } else { "Bat" },
    )
}

pub fn battery(ui: &Ui, palette: &Palette, area: Rect, percent: u8, charging: bool) {
    let ink = if charging {
        palette.status_success_fg
    } else if percent <= 15 {
        palette.status_danger_fg
    } else {
        palette.text_primary
    };
    battery_symbol(percent, charging).paint(ui, area, ink);
}

// Each output has its own texture namespace. Cache both hits and misses by
// asset, so that a slider or a weak signal does not read the disk every frame.
#[derive(Clone, Default)]
struct Cache(HashMap<String, Option<TextureHandle>>);

fn key() -> Id {
    Id::unique("nodalix-symbolic-icons")
}

pub fn invalidate(ctx: &Context) {
    ctx.data_mut(|data| data.remove::<Cache>(key()));
}

fn cached(
    ctx: &Context,
    name: &str,
    load: impl FnOnce() -> Option<TextureHandle>,
) -> Option<TextureHandle> {
    if let Some(texture) = ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<Cache>(key())
            .0
            .get(name)
            .cloned()
    }) {
        return texture;
    }
    // Textures must be created outside the context data lock.
    let texture = load();
    ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<Cache>(key())
            .0
            .insert(name.to_owned(), texture.clone());
    });
    texture
}

fn mask(pixels: &mut [u8]) {
    // White premultiplied by the original coverage. This preserves faint
    // waves, cut-outs and antialiasing when NodUI tints the same mask.
    for pixel in pixels.as_chunks_mut::<4>().0 {
        *pixel = [pixel[3]; 4];
    }
}

impl Symbol {
    fn path(&self) -> String {
        format!("icons/Nodalix-Icons/symbolic/{}-symbolic.svg", self.0)
    }

    fn load(&self, ctx: &Context) -> Option<TextureHandle> {
        let path = self.path();
        let mut pixels = apps::data_dirs(|key| std::env::var(key).ok())
            .into_iter()
            .find_map(|dir| icons::render(&dir.join(&path), SIDE))?;
        mask(&mut pixels);
        let image = ColorImage::from_rgba_premultiplied([SIDE as usize; 2], &pixels);
        Some(ctx.load_texture(self.0.as_ref(), image, TextureOptions::LINEAR))
    }

    pub fn paint(&self, ui: &Ui, area: Rect, ink: Rgba) {
        // Use the exact same transport artwork as Nodalia apps. The packaged
        // theme remains a fallback on builds without a particular vector.
        let transport = match self.0.as_ref() {
            "actions/media-playback-start" => Some("play"),
            "actions/media-playback-pause" => Some("pause"),
            "actions/media-skip-backward" => Some("skip-previous"),
            "actions/media-skip-forward" => Some("skip-next"),
            _ => None,
        };
        if let Some(icon) = transport.and_then(nodalia_theme::icons::get)
            && nodalia_theme::icons::paint(
                ui.painter(),
                area,
                icon,
                nodalia_theme::icons::Style::bold(color(ink)),
            )
        {
            return;
        }
        if let Some(texture) = cached(ui.ctx(), &self.0, || self.load(ui.ctx())) {
            let side = area.width().min(area.height()).min(20.0);
            let bounds = Rect::from_center_size(area.center(), Vec2::splat(side));
            egui::Image::new(&texture)
                .tint(color(ink))
                .paint_at(ui, bounds);
        } else {
            ui.painter().text(
                area.center(),
                Align2::CENTER_CENTER,
                self.1,
                FontId::proportional(10.0),
                color(ink),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Color32;

    #[test]
    fn playback_uses_available_nodalia_vectors() {
        for name in ["play", "pause", "skip-previous", "skip-next"] {
            assert!(nodalia_theme::icons::get(name).is_some());
        }
    }

    #[test]
    fn symbols_follow_device_state() {
        assert_eq!(speaker(0, false), speaker(90, true));
        assert_eq!(speaker(33, false).0, "status/audio-volume-low");
        assert_eq!(speaker(34, false).0, "status/audio-volume-medium");
        assert_eq!(speaker(67, false).0, "status/audio-volume-high");
        assert_eq!(speaker(101, false).0, "status/audio-volume-overamplified");
        assert_ne!(microphone(0, false), microphone(0, true));
        assert_eq!(percent(0.675), 68);
        assert_eq!(percent(1.5), 150);
        for (level, word) in [
            (0, "none"),
            (25, "weak"),
            (50, "ok"),
            (75, "good"),
            (76, "excellent"),
        ] {
            assert_eq!(
                wifi(level).0,
                format!("status/network-wireless-signal-{word}")
            );
        }
        assert_eq!(battery_symbol(0, false).0, "status/battery-level-0");
        assert_eq!(
            battery_symbol(99, true).0,
            "status/battery-level-90-charging"
        );
        assert_eq!(
            battery_symbol(100, true).0,
            "status/battery-level-100-charged"
        );
        assert_eq!(battery_symbol(120, false).0, "status/battery-level-100");
    }

    #[test]
    fn search_icons_use_only_the_last_extension_and_the_packaged_symbols() {
        let root = std::env::var_os("NODALIX_TEST_ICON_DATA");
        for (file, label) in [
            ("Ángulo.PdF", "PDF"),
            ("Notas.odt", "Documento"),
            ("Velocidades.XLSX", "Hoja de cálculo"),
            ("Vista.odp", "Presentación"),
            ("Ala.stp", "Modelo 3D"),
            ("Perfil.svg", "Dibujo"),
            ("Luz.JPEG", "Imagen"),
            ("Pista.flac", "Audio"),
            ("Clip.webm", "Vídeo"),
            ("Copia.tar.gz", "Comprimido"),
            ("Datos.pdf.desconocido", "Archivo"),
            ("sin extensión", "Archivo"),
        ] {
            let (kind, glyph) = file_kind(std::path::Path::new(file));
            assert_eq!(kind, label);
            if let Some(root) = &root {
                let icon = std::path::Path::new(root).join(glyph.path());
                assert!(icons::render(&icon, SIDE).is_some(), "{}", icon.display());
            }
        }
    }

    #[test]
    fn the_packaged_shell_can_draw_the_complete_status_set() {
        let mut symbols = vec![
            WIRED,
            OFFLINE,
            WIRELESS,
            DISCONNECTED,
            WIFI_OFF,
            BLUETOOTH,
            BLUETOOTH_OFF,
            QUIET,
            BELL,
            PLAY,
            PAUSE,
            PREVIOUS,
            NEXT,
            DARK,
            BRIGHTNESS,
            SETTINGS,
            SHARE,
            CHAT,
            DOCUMENT,
            SEARCH,
            POWER,
            MORE,
            EXPANDED,
            profile("balanced"),
            profile("power-saver"),
            profile("performance"),
            microphone(60, true),
            speaker(60, true),
        ];
        symbols.extend([0, 10, 35, 70, 90].map(wifi));
        symbols.extend([10, 50, 80, 110].map(|level| speaker(level, false)));
        symbols.extend([10, 50, 80].map(|level| microphone(level, false)));
        for level in (0..=100).step_by(10) {
            symbols.push(battery_symbol(level, false));
            symbols.push(battery_symbol(level, true));
        }
        let paths: std::collections::BTreeSet<_> = symbols.iter().map(Symbol::path).collect();
        assert_eq!(paths.len(), 62);
        // The native package check runs with its actual icon dependency installed.
        // Plain cargo tests also exercise the name mapping on machines without a desktop.
        if let Some(root) = std::env::var_os("NODALIX_TEST_ICON_DATA") {
            for path in paths {
                let file = std::path::Path::new(&root).join(path);
                assert!(
                    icons::render(&file, SIDE).is_some(),
                    "unreadable symbol: {}",
                    file.display()
                );
            }
        }
    }

    #[test]
    fn coverage_survives_tinting() {
        let mut bytes = [29, 33, 45, 255, 10, 12, 16, 89, 0, 0, 0, 0];
        mask(&mut bytes);
        assert_eq!(bytes, [255, 255, 255, 255, 89, 89, 89, 89, 0, 0, 0, 0]);
    }

    #[test]
    fn cache_is_per_screen_and_retries_misses_only_on_a_theme_change() {
        let first = Context::default();
        let other = Context::default();
        let mut loads = 0;
        for ctx in [&first, &first, &other] {
            assert!(
                cached(ctx, &WIRED.0, || {
                    loads += 1;
                    None
                })
                .is_none()
            );
        }
        assert_eq!(loads, 2);
        invalidate(&first);
        let fresh = cached(&first, &WIRED.0, || {
            Some(first.load_texture(
                "wired",
                ColorImage::filled([8, 8], Color32::WHITE),
                TextureOptions::LINEAR,
            ))
        })
        .unwrap();
        let again = cached(&first, &WIRED.0, || {
            panic!("a redraw must reuse the texture")
        })
        .unwrap();
        assert_eq!(fresh.id(), again.id());
        assert!(
            cached(&other, &WIRED.0, || panic!(
                "the other screen still has a cached miss"
            ))
            .is_none()
        );
        assert!(cached(&first, &OFFLINE.0, || None).is_none());
    }
}
