//! The Nodalia Design Language on Nodalia UI, set up for Nodalix OS: the system font, the
//! system's light or dark and text size, and the colours from the NDL tokens.

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui::{
    self,
    epaint::text::{FontData, FontDefinitions, FontTweak, VariationCoords},
    Color32, Context, FontFamily, FontId,
};
use nodalia_theme::for_egui::{self, color, Appearance};
use nodalia_theme::{Accent, Density, Mode, Palette, Rgba};

use crate::system::System;

/// The medium face, for buttons and row titles.
pub const MEDIUM: &str = "medium";
/// The semibold face, for headings.
pub const STRONG: &str = "strong";
/// The italic face.
pub const ITALIC: &str = "italic";

/// The colours and sizes the window draws with now.
pub struct Look {
    pub mode: Mode,
    pub palette: Palette,
    pub system: System,
}

/// Where the choice an app made over the desktop's, dark or light, is remembered.
fn forced() -> egui::Id {
    egui::Id::unique("nodalix-forced-dark")
}

impl Look {
    pub(crate) fn install(ctx: &Context, system: System) -> Self {
        ctx.set_fonts(fonts());
        ctx.add_font_provider(Arc::new(
            egui_system_font_provider::SystemFontProvider::new(),
        ));
        let mut look = Self {
            mode: Mode::Light,
            palette: Mode::Light.palette_with(Accent::Nodalix),
            system,
        };
        look.follow(ctx, system);
        look
    }

    /// Takes a new desktop appearance.
    pub(crate) fn follow(&mut self, ctx: &Context, system: System) {
        self.system = system;
        let dark = ctx.data(|d| d.get_temp::<bool>(forced()));
        self.mode = match (dark.unwrap_or(system.dark), system.high_contrast) {
            (false, false) => Mode::Light,
            (true, false) => Mode::Dark,
            (false, true) => Mode::LightHc,
            (true, true) => Mode::DarkHc,
        };
        self.palette = self.mode.palette_with(Accent::Nodalix);
        let appearance = Appearance {
            mode: self.mode,
            accent: Accent::Nodalix,
            density: Density::REGULAR,
            reduced_motion: system.reduced_motion,
        };
        for_egui::apply(ctx, &appearance);
        let scale = system.text_scale;
        ctx.all_styles_mut(|style| {
            for font in style.text_styles.values_mut() {
                font.size *= scale;
            }
            style.interaction.selectable_labels = false;
            style.animation_time = if system.reduced_motion { 0.0 } else { 0.14 };
        });
    }

    /// Draws dark or light whatever the desktop says; `None` follows the desktop again.
    pub fn force_dark(&mut self, ctx: &Context, dark: Option<bool>) {
        if ctx.data(|d| d.get_temp::<bool>(forced())) != dark {
            ctx.data_mut(|d| match dark {
                Some(dark) => {
                    d.insert_temp(forced(), dark);
                }
                None => d.remove::<bool>(forced()),
            });
            self.follow(ctx, self.system);
        }
    }

    pub fn color(&self, value: Rgba) -> Color32 {
        color(value)
    }

    pub fn ink(&self) -> Color32 {
        color(self.palette.text_primary)
    }

    pub fn quiet(&self) -> Color32 {
        color(self.palette.text_secondary)
    }

    pub fn faint(&self) -> Color32 {
        color(self.palette.text_tertiary)
    }

    /// A text size in points, grown with the system's text size.
    pub fn size(&self, points: f32) -> f32 {
        points * self.system.text_scale
    }

    pub fn regular(&self, points: f32) -> FontId {
        FontId::proportional(self.size(points))
    }

    pub fn medium(&self, points: f32) -> FontId {
        FontId::new(self.size(points), FontFamily::Name(MEDIUM.into()))
    }

    pub fn strong(&self, points: f32) -> FontId {
        FontId::new(self.size(points), FontFamily::Name(STRONG.into()))
    }

    /// The colours the theme's shared parts draw with.
    pub fn shared(&self) -> nodalia_theme::creator::Look {
        nodalia_theme::creator::Look::new(self.palette)
            .strong_family(FontFamily::Name(STRONG.into()))
            .medium_family(FontFamily::Name(MEDIUM.into()))
    }
}

/// Where a font file is: the usual places of each distribution first, then what fontconfig says.
fn find(file: &str, pattern: &str) -> Option<PathBuf> {
    let places = [
        "/usr/share/fonts/Adwaita",
        "/usr/share/fonts/adwaita-sans-fonts",
        "/usr/share/fonts/adwaita-mono-fonts",
        "/usr/share/fonts/truetype/adwaita",
        "/usr/share/fonts/opentype/adwaita",
    ];
    if let Some(found) = places
        .iter()
        .map(|p| PathBuf::from(p).join(file))
        .find(|p| p.is_file())
    {
        return Some(found);
    }
    let answer = std::process::Command::new("fc-match")
        .args(["--format=%{file}", pattern])
        .output()
        .ok()?;
    let path = PathBuf::from(String::from_utf8(answer.stdout).ok()?);
    path.is_file().then_some(path)
}

/// Adwaita Sans and Mono, as the rest of Nodalix uses, with Nodalia UI's own fonts behind them
/// for symbols and emoji. Nothing is shipped with the apps: a system without them still reads.
fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let fallback = |fonts: &FontDefinitions, family: &FontFamily| {
        fonts.families.get(family).cloned().unwrap_or_default()
    };
    let proportional = fallback(&fonts, &FontFamily::Proportional);
    let monospace = fallback(&fonts, &FontFamily::Monospace);
    let read = |file: &str, pattern: &str| find(file, pattern).and_then(|p| std::fs::read(p).ok());
    let faces = [
        (
            "sans",
            read("AdwaitaSans-Regular.ttf", "Adwaita Sans"),
            vec![(FontFamily::Proportional, None)],
        ),
        (
            MEDIUM,
            read("AdwaitaSans-Regular.ttf", "Adwaita Sans:weight=medium"),
            vec![(FontFamily::Name(MEDIUM.into()), Some(500.0))],
        ),
        (
            STRONG,
            read("AdwaitaSans-Regular.ttf", "Adwaita Sans:weight=semibold"),
            vec![(FontFamily::Name(STRONG.into()), Some(650.0))],
        ),
        (
            ITALIC,
            read("AdwaitaSans-Italic.ttf", "Adwaita Sans:style=italic"),
            vec![(FontFamily::Name(ITALIC.into()), None)],
        ),
        (
            "mono",
            read("AdwaitaMono-Regular.ttf", "Adwaita Mono,monospace"),
            vec![(FontFamily::Monospace, None)],
        ),
    ];
    for (name, data, families) in faces {
        let found = data.is_some();
        if let Some(data) = data {
            let weight = families.first().and_then(|(_, w)| *w);
            let mut data = FontData::from_owned(data);
            if let Some(weight) = weight {
                data = data.tweak(FontTweak {
                    coords: VariationCoords::new([("wght", weight)]),
                    ..Default::default()
                });
            }
            fonts.font_data.insert(name.to_string(), Arc::new(data));
        }
        for (family, _) in families {
            let mut list = if family == FontFamily::Monospace {
                monospace.clone()
            } else {
                proportional.clone()
            };
            if found {
                list.insert(0, name.to_string());
            }
            fonts.families.insert(family, list);
        }
    }
    fonts
}

/// The fill of a selected or hovered row, between nothing and `selected`.
pub fn row_fill(look: &Look, hover: f32, selected: bool) -> Color32 {
    // A tint of the text's colour shows on the window and on an island, in light and in dark.
    let strength = if selected { 0.09 } else { 0.045 * hover };
    look.ink().gamma_multiply(strength)
}

/// The stroke that shows where the keyboard is.
pub fn focus_ring(look: &Look) -> egui::Stroke {
    egui::Stroke::new(2.0, color(look.palette.border_focus))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_face_has_something_to_draw_with() {
        let fonts = fonts();
        for family in [
            FontFamily::Proportional,
            FontFamily::Monospace,
            FontFamily::Name(MEDIUM.into()),
            FontFamily::Name(STRONG.into()),
            FontFamily::Name(ITALIC.into()),
        ] {
            let list = fonts.families.get(&family).expect("the family");
            assert!(!list.is_empty(), "{family:?}");
            assert!(list.iter().all(|f| fonts.font_data.contains_key(f)));
        }
    }
}
