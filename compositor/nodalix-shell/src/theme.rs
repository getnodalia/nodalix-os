// SPDX-License-Identifier: GPL-3.0-or-later
//! The Nodalia look as the desktop has it: its light or dark, its font.

use std::{process::Command, sync::Arc};

use egui::{FontData, FontDefinitions, FontFamily};
use nodalia_theme::{
    Accent, Density, Mode, Palette,
    for_egui::{self, Appearance},
};

/// Sets the Nodalia look and the system font on a new context.
pub fn install(ctx: &egui::Context, mode: Mode, font: Option<Vec<u8>>) -> Palette {
    if let Some(font) = font {
        let mut fonts = FontDefinitions::default();
        fonts
            .font_data
            .insert("sans".into(), Arc::new(FontData::from_owned(font)));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "sans".into());
        ctx.set_fonts(fonts);
    }
    for_egui::apply(
        ctx,
        &Appearance {
            mode,
            accent: Accent::Nodalix,
            density: Density::REGULAR,
            reduced_motion: !animations(),
        },
    );
    mode.palette_with(Accent::Nodalix)
}

/// The compositor provides the filtered backdrop. Keep text and controls at
/// full opacity, and let users of reduced transparency opt out for the session.
pub fn glass(ink: nodalia_theme::Rgba, opacity: f32) -> egui::Color32 {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let ink = for_egui::color(ink);
    if *ENABLED.get_or_init(|| std::env::var("NODALIX_BLUR").as_deref() != Ok("0")) {
        ink.gamma_multiply(opacity)
    } else {
        ink
    }
}

/// Shared material for menus, search, authentication and the session lock.
pub fn card(rect: egui::Rect, palette: &Palette) -> egui::Shape {
    use egui::{
        Color32, Shape, Stroke, StrokeKind,
        epaint::{RectShape, Shadow},
    };
    let shadow = Shadow {
        offset: [0, 4],
        blur: 20,
        spread: 0,
        color: Color32::from_black_alpha(42),
    };
    Shape::Vec(vec![
        Shape::Rect(shadow.as_shape(rect, 20)),
        Shape::Rect(RectShape::new(
            rect,
            20,
            glass(palette.surface_panel, 0.72),
            Stroke::new(1.0, Color32::from_white_alpha(48)),
            StrokeKind::Inside,
        )),
    ])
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
        Some("color-scheme" | "enable-animations" | "icon-theme")
    )
}

/// Keep explicit user choices. A plain session without a desktop schema uses the OS artwork.
pub fn icon_theme() -> Option<String> {
    Some(setting("icon-theme").unwrap_or_else(|| "Nodalix-Icons".into()))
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
    #[test]
    fn only_appearance_changes_refresh_the_shell() {
        for line in [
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
