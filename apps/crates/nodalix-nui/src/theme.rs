//! The Nodalia Design Language on Nodalia UI, set up for Nodalix OS: the system font, the
//! system's light or dark and text size, and the colours from the NDL tokens.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui::{
    self,
    epaint::text::{FontData, FontDefinitions, FontTweak, VariationCoords},
    Color32, Context, FontFamily, FontId,
};
use nodalia_theme::for_egui::{self, color, Appearance};
use nodalia_theme::{Density, Mode, Palette, Rgba};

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
        ctx.set_fonts(fonts(Path::new(ARCO)));
        ctx.add_font_provider(Arc::new(
            egui_system_font_provider::SystemFontProvider::new(),
        ));
        let mut look = Self {
            mode: Mode::Light,
            palette: Mode::Light.palette_with(system.accent.token()),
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
        self.palette = self.mode.palette_with(system.accent.token());
        let appearance = Appearance {
            mode: self.mode,
            accent: system.accent.token(),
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
            style.visuals.menu_corner_radius = egui::CornerRadius::same(14);
            style.visuals.popup_shadow = egui::epaint::Shadow {
                offset: [0, 5],
                blur: 20,
                spread: 0,
                color: Color32::from_black_alpha(if system.high_contrast {
                    0
                } else if system.dark {
                    68
                } else {
                    32
                }),
            };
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

/// Where `nodalix-fonts` puts Nodalia Arco.
const ARCO: &str = "/usr/share/fonts/nodalia";

/// A face of the interface: its file in [`ARCO`], and the Adwaita one that stands in for it.
struct Face {
    name: &'static str,
    family: FontFamily,
    arco: Option<&'static str>,
    adwaita: &'static str,
    pattern: &'static str,
    /// Arco has a file for each weight; Adwaita Sans is one variable file set to this one.
    weight: Option<f32>,
}

fn faces() -> [Face; 5] {
    let sans = |name, family, arco, pattern, weight| Face {
        name,
        family,
        arco: Some(arco),
        adwaita: "AdwaitaSans-Regular.ttf",
        pattern,
        weight,
    };
    let named = |name: &str| FontFamily::Name(name.into());
    [
        sans(
            "sans",
            FontFamily::Proportional,
            "NodaliaArco-Regular.ttf",
            "Adwaita Sans",
            None,
        ),
        sans(
            MEDIUM,
            named(MEDIUM),
            "NodaliaArco-Medium.ttf",
            "Adwaita Sans:weight=medium",
            Some(500.0),
        ),
        sans(
            STRONG,
            named(STRONG),
            "NodaliaArco-SemiBold.ttf",
            "Adwaita Sans:weight=semibold",
            Some(650.0),
        ),
        Face {
            adwaita: "AdwaitaSans-Italic.ttf",
            ..sans(
                ITALIC,
                named(ITALIC),
                "NodaliaArco-Italic.ttf",
                "Adwaita Sans:style=italic",
                None,
            )
        },
        Face {
            name: "mono",
            family: FontFamily::Monospace,
            arco: Some("NodaliaArcoMono-Regular.ttf"),
            adwaita: "AdwaitaMono-Regular.ttf",
            pattern: "Adwaita Mono,monospace",
            weight: None,
        },
    ]
}

// Fontconfig may match a web font when Adwaita isn't installed. Passing a
// compressed WOFF container to the native text renderer panics on first paint.
fn fallback_font(bytes: Vec<u8>) -> Option<FontData> {
    let signature = bytes.get(..4)?;
    matches!(signature, b"\x00\x01\x00\x00" | b"OTTO" | b"ttcf" | b"true")
        .then(|| FontData::from_owned(bytes))
}

impl Face {
    /// Arco's file when `arco` has it, else Adwaita's at the face's weight.
    fn read(&self, arco: &Path) -> Option<FontData> {
        if let Some(data) = self
            .arco
            .and_then(|file| std::fs::read(arco.join(file)).ok())
        {
            return Some(FontData::from_owned(data));
        }
        let data = fallback_font(std::fs::read(find(self.adwaita, self.pattern)?).ok()?)?;
        Some(match self.weight {
            Some(weight) => data.tweak(FontTweak {
                coords: VariationCoords::new([("wght", weight)]),
                ..Default::default()
            }),
            None => data,
        })
    }
}

const EMOJI_FILE: &str = "NodaliaEmoji-Regular.ttf";
const EMOJI_NAME: &str = "Nodalia Emoji";

/// Map the package file like NodUI's system provider. Windows and families can share the
/// same pages without embedding the font or copying its contents into every process.
fn emoji_face(dir: &Path) -> Option<FontData> {
    use fontique::{SourceCache, SourceCacheOptions, SourceId, SourceInfo, SourceKind};

    let source = SourceInfo::new(
        SourceId::new(),
        SourceKind::Path(dir.join(EMOJI_FILE).into()),
    );
    let blob = SourceCache::new(SourceCacheOptions::default()).get(&source)?;
    let (bytes, _) = blob.into_raw_parts();
    Some(FontData::from_blob(bytes, 0))
}

/// Keep Arco (or Adwaita) first for ordinary text. The generic system provider may find
/// Unifont before reaching its emoji query, so prefer the installed colour face explicitly.
/// Recovery sessions without the optional file keep all of NodUI's built-in fallbacks.
fn fonts(arco: &Path) -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let behind = |family: &FontFamily| fonts.families.get(family).cloned().unwrap_or_default();
    let proportional = behind(&FontFamily::Proportional);
    let monospace = behind(&FontFamily::Monospace);
    let emoji = emoji_face(arco).map(Arc::new);
    if let Some(data) = &emoji {
        fonts
            .font_data
            .insert(EMOJI_NAME.to_owned(), Arc::clone(data));
    }
    for face in faces() {
        let mut list = if face.family == FontFamily::Monospace {
            monospace.clone()
        } else {
            proportional.clone()
        };
        if emoji.is_some() {
            list.insert(0, EMOJI_NAME.to_owned());
        }
        if let Some(data) = face.read(arco) {
            fonts
                .font_data
                .insert(face.name.to_string(), Arc::new(data));
            list.insert(0, face.name.to_string());
        }
        fonts.families.insert(face.family, list);
    }
    fonts
}

/// The fill of a selected or hovered row, between nothing and `selected`.
pub fn row_fill(look: &Look, hover: f32, selected: bool) -> Color32 {
    // A tint of the text's colour shows on the window and on an island, in light and in dark.
    let t = hover.clamp(0.0, 1.0);
    let ease = t * t * (3.0 - 2.0 * t);
    if selected {
        let opacity = if look.system.high_contrast {
            0.24
        } else {
            0.13
        };
        look.color(look.palette.accent_default)
            .gamma_multiply(opacity + ease * 0.04)
    } else {
        look.ink().gamma_multiply(if look.system.high_contrast {
            0.12 * ease
        } else {
            0.055 * ease
        })
    }
}

/// The stroke that shows where the keyboard is.
pub fn focus_ring(look: &Look) -> egui::Stroke {
    egui::Stroke::new(2.0, color(look.palette.border_focus))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_window_can_change_accent_without_losing_its_own_mode() {
        let ctx = Context::default();
        let mut desktop = System::default();
        let mut look = Look::install(&ctx, desktop);
        look.force_dark(&ctx, Some(true));
        for (_, name, _) in nodalix_accent::ACCENTS {
            desktop.accent = nodalix_accent::Tone::from_key(name).unwrap();
            look.follow(&ctx, desktop);
            assert_eq!(look.mode, Mode::Dark);
            assert_eq!(
                look.palette.accent_default,
                Mode::Dark
                    .palette_with(desktop.accent.token())
                    .accent_default
            );
        }
        look.force_dark(&ctx, None);
        assert_eq!(look.mode, Mode::Light);
        assert_eq!(look.system.accent, desktop.accent);
    }

    #[test]
    fn a_web_font_match_falls_back_to_the_embedded_face() {
        for bytes in [b"wOF2".as_slice(), b"wOFF", b"OT", b""] {
            assert!(fallback_font(bytes.to_vec()).is_none());
        }
        let defaults = FontDefinitions::default();
        let name = &defaults.families[&FontFamily::Proportional][0];
        let font = &defaults.font_data[name];
        assert!(fallback_font(font.font.as_ref().as_ref().to_vec()).is_some());
    }

    #[test]
    fn every_face_has_something_to_draw_with() {
        let fonts = fonts(Path::new("/nowhere"));
        assert!(!fonts.font_data.contains_key(EMOJI_NAME));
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

    #[test]
    fn arco_leads_every_text_face_where_it_is_installed() {
        let dir = std::env::temp_dir().join(format!("nodalix-arco-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a folder");
        assert!(faces().iter().any(|face| {
            face.family == FontFamily::Monospace && face.arco == Some("NodaliaArcoMono-Regular.ttf")
        }));
        for file in faces().iter().filter_map(|f| f.arco) {
            std::fs::write(dir.join(file), file).expect("a face");
        }
        std::fs::write(dir.join(EMOJI_FILE), b"colour fixture").expect("emoji fixture");
        let fonts = fonts(&dir);
        std::fs::remove_dir_all(&dir).expect("clean up");
        for face in faces() {
            let Some(file) = face.arco else { continue };
            let stack = &fonts.families[&face.family];
            assert_eq!(stack[0], face.name);
            assert_eq!(stack[1], EMOJI_NAME);
            assert_eq!(stack.iter().filter(|name| *name == EMOJI_NAME).count(), 1);
            assert_eq!(fonts.font_data[EMOJI_NAME].bytes(), b"colour fixture");
            let data = &fonts.font_data[face.name];
            let bytes: &[u8] = (*data.font).as_ref();
            assert_eq!(bytes, file.as_bytes());
            // Each file is already at its weight: asking for one again would do nothing.
            assert_eq!(data.tweak, FontTweak::default());
        }
    }
}
