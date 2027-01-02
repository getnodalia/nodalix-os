// SPDX-License-Identifier: GPL-3.0-or-later
//! The Nodalia look as the desktop has it: its light or dark, its font.

use std::{process::Command, sync::Arc};

use egui::{FontData, FontDefinitions, FontFamily};
use nodalia_theme::{
    Density, Mode, Palette,
    for_egui::{self, Appearance},
};

use nodalix_accent::{Tone, icons};

// The renderers take a snapshot at decode time. No file or bus reads per frame.
static STYLE: std::sync::RwLock<icons::Style> = std::sync::RwLock::new(icons::Style::DEFAULT);

pub fn icon_style() -> icons::Style {
    *STYLE.read().unwrap_or_else(|e| e.into_inner())
}

pub fn accent() -> Tone {
    icon_style().tone
}

pub fn set_accent(tone: Tone) {
    STYLE.write().unwrap_or_else(|e| e.into_inner()).tone = tone;
}

pub(crate) fn set_icon_mode(mode: Mode) -> bool {
    let mut style = STYLE.write().unwrap_or_else(|e| e.into_inner());
    let was_dark = style.dark();
    style.desktop_dark = matches!(mode, Mode::Dark | Mode::DarkHc);
    was_dark != style.dark()
}

pub(crate) fn update_icons(line: &str) -> bool {
    STYLE
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .take_line(line)
}

pub(crate) fn load_icons() {
    if let Ok(result) = Command::new("gsettings")
        .args(["list-recursively", icons::SCHEMA])
        .output()
        && result.status.success()
    {
        for line in String::from_utf8_lossy(&result.stdout).lines() {
            update_icons(line);
        }
    }
}

pub fn load_accent() {
    set_accent(
        setting("accent-color")
            .as_deref()
            .and_then(Tone::from_key)
            .unwrap_or_default(),
    );
}

/// Keep smooth edges while fitting thin Arco stems to the physical pixel grid.
/// Do not change global DPI or the sizes requested by applications.
fn shell_font(bytes: Vec<u8>) -> FontData {
    use egui::epaint::text::{HintingTarget, SmoothHinting};
    let mut font = FontData::from_owned(bytes);
    font.tweak.hinting = Some(true);
    font.tweak.hinting_target = HintingTarget::Smooth(SmoothHinting {
        light: false,
        symmetric_rendering: false,
        preserve_linear_metrics: false,
    });
    font.tweak.subpixel_binning = Some(false);
    font
}

/// Sets the Nodalia look and the system font on a new context.
pub fn install(ctx: &egui::Context, mode: Mode, font: Option<Vec<u8>>) -> Palette {
    if let Some(font) = font {
        let mut fonts = FontDefinitions::default();
        fonts
            .font_data
            .insert("sans".into(), Arc::new(shell_font(font)));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "sans".into());
        ctx.set_fonts(fonts);
    }
    let token = accent().token();
    for_egui::apply(
        ctx,
        &Appearance {
            mode,
            accent: token,
            density: Density::REGULAR,
            reduced_motion: !animations(),
        },
    );
    mode.palette_with(token)
}

/// Keep panel colours and surface opacity in sync for the whole session.
pub fn blur_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("NODALIX_BLUR").as_deref() != Ok("0"))
}

/// The compositor provides the filtered backdrop. Keep text and controls at
/// full opacity, and let users of reduced transparency opt out for the session.
pub fn glass(ink: nodalia_theme::Rgba, opacity: f32) -> egui::Color32 {
    let ink = for_egui::color(ink);
    if blur_enabled() {
        ink.gamma_multiply(opacity)
    } else {
        ink
    }
}

/// The opacity range keeps labels legible while the dock can reveal more of the picture.
#[derive(Clone, Copy, Debug, Hash)]
pub enum Finish {
    Panel,
    Dock,
    Desktop,
    Widget,
    Notice,
    Grid,
    Folder,
}

fn tint(ink: egui::Color32, finish: Finish, t: f32) -> egui::Color32 {
    use egui::Color32;
    let light = ink.r() > 128;
    let (top, bottom) = match finish {
        Finish::Panel => (0.60, 0.50),
        Finish::Dock => (0.39, 0.30),
        Finish::Desktop => (0.47, 0.38),
        Finish::Widget => (0.49, 0.40),
        Finish::Notice => (0.64, 0.54),
        Finish::Grid => (0.44, 0.32),
        Finish::Folder => (0.59, 0.46),
    };
    let (sky, base) = if light {
        (Color32::WHITE, Color32::from_rgb(211, 221, 234))
    } else {
        (Color32::from_rgb(52, 59, 72), Color32::from_rgb(10, 13, 20))
    };
    let top_ink = ink.lerp_to_gamma(sky, 0.70);
    let base_ink = ink.lerp_to_gamma(base, 0.54);
    // A soft shoulder at each end avoids a visible band at the bottom of a menu.
    let t = t * t * (3.0 - 2.0 * t);
    // A little more frost behind dark lettering in the light palette.
    let amount = top + (bottom - top) * t + if light { 0.06 } else { 0.0 };
    top_ink.lerp_to_gamma(base_ink, t).gamma_multiply(amount)
}

/// Reuse a cached texture per surface style. NodUI clips the texture to the
/// original rounded rectangle, including the antialiased edge, in one draw.
pub fn material(
    ctx: &egui::Context,
    rect: egui::Rect,
    radius: u8,
    ink: nodalia_theme::Rgba,
    finish: Finish,
    opacity: f32,
) -> egui::Shape {
    use egui::{Color32, ColorImage, Id, Rect, TextureHandle, TextureOptions, epaint::RectShape};
    let ink = for_egui::color(ink);
    if !blur_enabled() {
        return egui::Shape::rect_filled(rect, radius, ink.gamma_multiply(opacity));
    }
    let key = Id::unique(("nodalix-glass", ink.to_array(), finish));
    let texture = ctx.data(|data| data.get_temp::<TextureHandle>(key));
    let texture = texture.unwrap_or_else(|| {
        let width = if matches!(finish, Finish::Dock | Finish::Desktop | Finish::Widget) {
            48
        } else {
            1
        };
        let colors = (0..width * 64).map(|i| {
            let y = (i / width) as f32 / 63.;
            let base = tint(ink, finish, y);
            if width == 1 {
                return base;
            }
            // Broad, off-centre reflection. No outline or moving shine.
            let x = (i % width) as f32 / (width - 1) as f32;
            let glow = (1. - (x - 0.18).abs()).max(0.).powi(3) * (1. - y).powi(2);
            let reflected = x.powi(3) * y.powi(2);
            let sheen = if ink.r() > 128 {
                Color32::WHITE
            } else {
                Color32::from_rgb(146, 182, 214)
            };
            base.lerp_to_gamma(sheen, 0.095 * glow + 0.036 * reflected)
        });
        let image = ColorImage::new([width, 64], colors.collect());
        let texture = ctx.load_texture("glass", image, TextureOptions::LINEAR);
        ctx.data_mut(|data| data.insert_temp(key, texture.clone()));
        texture
    });
    let uv = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    let fill = Color32::WHITE.gamma_multiply(opacity);
    let body = RectShape::filled(rect, radius, fill);
    egui::Shape::Rect(body.with_texture(texture.id(), uv))
}

/// A single, soft contact shadow and the same silhouette as the compositor's
/// backdrop. This leaves the dock icons, their shadows and text untouched.
pub fn floating(
    ctx: &egui::Context,
    rect: egui::Rect,
    palette: &Palette,
    finish: Finish,
) -> egui::Shape {
    use egui::{Color32, Shape, epaint::Shadow};
    let dock = matches!(finish, Finish::Dock);
    let radius = if dock { 18 } else { 20 };
    let depth = if for_egui::color(palette.surface_panel).r() > 128 {
        22
    } else {
        38
    };
    let shadow = Shadow {
        offset: [0, if dock { 2 } else { 4 }],
        blur: if dock { 10 } else { 20 },
        spread: 0,
        color: Color32::from_black_alpha(depth),
    };
    Shape::Vec(vec![
        Shape::Rect(shadow.as_shape(rect, radius)),
        material(ctx, rect, radius, palette.surface_panel, finish, 1.),
    ])
}

/// Shared material for menus, search, authentication and the session lock.
pub fn card(ctx: &egui::Context, rect: egui::Rect, palette: &Palette) -> egui::Shape {
    use egui::{Color32, Shape, epaint::Shadow};
    let shadow = Shadow {
        offset: [0, 6],
        blur: 24,
        spread: 0,
        color: Color32::from_black_alpha(if for_egui::color(palette.surface_panel).r() > 128 {
            24
        } else {
            44
        }),
    };
    Shape::Vec(vec![
        Shape::Rect(shadow.as_shape(rect, 20)),
        material(ctx, rect, 20, palette.surface_panel, Finish::Panel, 1.0),
    ])
}

/// The active password field. A short mark conveys focus without framing the input.
pub fn password_field(ui: &egui::Ui, rect: egui::Rect, palette: &Palette, wrong: bool) {
    let ink = if wrong {
        palette.status_danger_fg
    } else {
        palette.accent_default
    };
    let ink = for_egui::color(ink);
    let fill = for_egui::color(palette.control_bg).lerp_to_gamma(ink, 0.08);
    let fill = if blur_enabled() {
        fill.gamma_multiply(0.58)
    } else {
        fill
    };
    ui.painter().rect_filled(rect, 12.0, fill);
    let at = egui::pos2(rect.center().x, rect.bottom() - 3.0);
    let mark = egui::Rect::from_center_size(at, egui::vec2(30.0, 2.0));
    ui.painter().rect_filled(mark, 1.0, ink);
}

/// The lock centres its dots. Network and permission prompts start at the left.
/// Only the character count reaches the painter, never the secret.
pub fn password_dots(
    ui: &egui::Ui,
    rect: egui::Rect,
    palette: &Palette,
    length: usize,
    centered: bool,
) {
    let pitch = if centered { 12.0 } else { 9.0 };
    let shown = length.min(((rect.width() - 28.0).max(0.0) / pitch) as usize);
    let first = if centered {
        rect.center().x - shown.saturating_sub(1) as f32 * pitch * 0.5
    } else {
        rect.left() + 18.0
    };
    let ink = for_egui::color(palette.text_primary);
    let radius = if centered { 3.5 } else { 3.0 };
    for index in 0..shown {
        let at = egui::pos2(first + index as f32 * pitch, rect.center().y);
        ui.painter().circle_filled(at, radius, ink);
    }
}

/// What `gsettings` says a key of the desktop's interface is, without its quotes.
pub fn setting(key: &str) -> Option<String> {
    let answer = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", key])
        .output()
        .ok()?;
    let value = String::from_utf8(answer.stdout).ok()?;
    let value = value.trim().trim_matches('\'');
    (answer.status.success() && !value.is_empty()).then(|| value.to_owned())
}

/// Dark or light, as the desktop has it now.
pub fn mode() -> Mode {
    match setting("color-scheme") {
        Some(scheme) if scheme == "prefer-dark" => Mode::Dark,
        _ => Mode::Light,
    }
}

/// The key before the colon in a line from gsettings monitor.
pub fn appearance_key(line: &str) -> bool {
    matches!(
        line.split_once(':').map(|(key, _)| key.trim()),
        Some("color-scheme" | "enable-animations" | "icon-theme" | "accent-color")
    )
}

/// Preserve explicit user choices. The icon resolver knows which fallback themes are installed.
pub fn icon_theme() -> Option<String> {
    setting("icon-theme")
}

/// Same override as the window engine. Read at theme setup, never in the render loop.
fn animations() -> bool {
    match std::env::var("NODALIX_ANIMATIONS") {
        Ok(value) => value != "0",
        Err(_) => setting("enable-animations").as_deref() != Some("false"),
    }
}

/// A shared, reversible emphasis for keyboard and pointer. NodUI requests frames only
/// while moving. The hit box stays fixed, even when the icon grows.
pub fn emphasis(ctx: &egui::Context, id: egui::Id, active: bool) -> f32 {
    let duration = ctx.global_style().animation_time;
    if duration <= 0.0 {
        return f32::from(u8::from(active));
    }
    let t = ctx.animate_bool_with_time(id.with("emphasis"), active, duration);
    t * t * (3.0 - 2.0 * t)
}

/// The same regular face as the system apps. Fontconfig can find a user installation
/// or substitute a font on a development system without the Nodalix package.
pub fn font() -> Option<Vec<u8>> {
    if let Ok(bytes) = std::fs::read("/usr/share/fonts/nodalia/NodaliaArco-Regular.ttf") {
        return Some(bytes);
    }
    let answer = Command::new("fc-match")
        .args(["--format=%{file}", "Nodalia Arco"])
        .output()
        .ok()?;
    std::fs::read(String::from_utf8(answer.stdout).ok()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodalia_theme::Accent;

    #[test]
    fn arco_uses_horizontal_grid_fitting_without_monochrome_edges() {
        let font = shell_font(Vec::new());
        assert_eq!(font.tweak.hinting, Some(true));
        let egui::epaint::text::HintingTarget::Smooth(smooth) = font.tweak.hinting_target else {
            panic!("expected antialiasing")
        };
        assert!(!smooth.preserve_linear_metrics && !smooth.light);
    }

    #[test]
    fn every_surface_has_a_gradual_tint_in_both_modes() {
        use Finish::{Dock, Folder, Grid, Notice, Panel};
        for mode in [Mode::Light, Mode::Dark] {
            let ink = for_egui::color(mode.palette_with(Accent::Nodalix).surface_panel);
            for kind in [
                Panel,
                Dock,
                Notice,
                Grid,
                Folder,
                Finish::Desktop,
                Finish::Widget,
            ] {
                let top = tint(ink, kind, 0.0);
                let middle = tint(ink, kind, 0.5);
                let bottom = tint(ink, kind, 1.0);
                assert!(top.a() > middle.a() && middle.a() > bottom.a());
                assert!(bottom.a() > 0 && top.a() < 255);
                // Keep at least 30% of the filtered backdrop visible even
                // under the densest tint. Do not attenuate the text itself.
                assert!(top.a() <= 180, "{kind:?} hides the backdrop");
                assert!(top.r() > bottom.r());
                let ramp: Vec<_> = (0..64)
                    .map(|i| tint(ink, kind, i as f32 / 63.0).a())
                    .collect();
                assert!(
                    ramp.windows(2)
                        .all(|pair| pair[0] >= pair[1] && pair[0] - pair[1] <= 3)
                );
            }
        }
    }

    #[test]
    fn cards_have_no_outline_in_either_theme() {
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320.0, 180.0));
        for mode in [Mode::Light, Mode::Dark] {
            let palette = mode.palette_with(Accent::Nodalix);
            let ctx = egui::Context::default();
            let egui::Shape::Vec(layers) = card(&ctx, rect, &palette) else {
                panic!("missing card layers");
            };
            let Some(egui::Shape::Rect(panel)) = layers.last() else {
                panic!("missing card surface");
            };
            assert_eq!(panel.rect, rect);
            assert_eq!(panel.stroke, egui::Stroke::NONE);
            assert!(panel.fill.a() > 0);
        }
    }

    #[test]
    fn only_appearance_changes_refresh_the_shell() {
        for line in [
            "accent-color: 'purple'",
            "icon-theme: 'Nodalix-Icons-Flat'",
            "color-scheme: 'prefer-dark'",
            "enable-animations: false",
        ] {
            assert!(appearance_key(line));
        }
        for line in [
            "cursor-theme: 'Nodalix'",
            "font-name: 'icon-theme'",
            "icon-theme",
        ] {
            assert!(!appearance_key(line));
        }
    }

    fn sample(ctx: &egui::Context, when: f64, on: bool) -> f32 {
        let mut value = 0.0;
        let mut frame = ctx.run_ui(
            egui::RawInput {
                time: Some(when),
                ..Default::default()
            },
            |ui| {
                value = emphasis(ui.ctx(), ui.scope_id().with("test"), on);
            },
        );
        frame.textures_delta.clear();
        value
    }

    #[test]
    fn emphasis_reverses_and_settles_at_different_refresh_rates() {
        for hz in [60, 90, 120, 144] {
            let ctx = egui::Context::default();
            ctx.global_style_mut(|s| s.animation_time = 0.16);
            assert_eq!(sample(&ctx, 0.0, false), 0.0);
            let mut last = 0.0;
            for step in 1..=hz / 12 {
                let v = sample(&ctx, f64::from(step) / f64::from(hz), true);
                assert!(v >= last && v <= 1.0);
                last = v;
            }
            assert!(last > 0.0 && last < 1.0);
            for step in hz / 12 + 1..=hz / 2 {
                let v = sample(&ctx, f64::from(step) / f64::from(hz), false);
                assert!(v <= last && v >= 0.0);
                last = v;
            }
            assert_eq!(last, 0.0);
        }
    }

    #[test]
    fn reduced_motion_changes_state_in_one_frame() {
        let ctx = egui::Context::default();
        ctx.global_style_mut(|s| s.animation_time = 0.0);
        assert_eq!(sample(&ctx, 0.0, false), 0.0);
        assert_eq!(sample(&ctx, 0.001, true), 1.0);
        assert_eq!(sample(&ctx, 0.002, false), 0.0);
    }
}
