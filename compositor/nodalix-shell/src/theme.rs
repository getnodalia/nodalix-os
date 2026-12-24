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
            reduced_motion: false,
        },
    );
    mode.palette_with(Accent::Nodalix)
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

/// Adwaita Sans, as the rest of Nodalix uses. Nodalia UI's own font stands in without it.
pub fn font() -> Option<Vec<u8>> {
    let answer = Command::new("fc-match")
        .args(["--format=%{file}", "Adwaita Sans"])
        .output()
        .ok()?;
    std::fs::read(String::from_utf8(answer.stdout).ok()?).ok()
}
