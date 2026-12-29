//! Icons and screenshots as textures, each decoded or asked for once.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use nodalix_nui::theme::Look;
use nodalix_nui::ui::{self, pos2, Align2, Color32, CornerRadius, Rect, TextureHandle, Ui};
use tienda_core::model::{App, Icon, Source};

use crate::service::{decode, Rgba};

/// The suite's icons, shipped with the Store: the icon theme does not have them all.
macro_rules! suite {
    ($($name:literal),*) => {
        &[$(($name, include_bytes!(concat!("../../../data/icons/", $name, ".png")) as &[u8])),*]
    };
}
const SUITE: &[(&str, &[u8])] = suite!(
    "abaco",
    "agora",
    "anima",
    "brujula",
    "buzon",
    "celdas",
    "circuito",
    "codigo",
    "forja",
    "hito",
    "lamina",
    "letra",
    "luz",
    "nodalia-launcher",
    "orbe",
    "papel",
    "pliego",
    "pluma",
    "pulso",
    "toma",
    "torno",
    "trama",
    "vinilo",
    "vortia",
    "lienzo"
);

/// The icons of the apps of other makers, taken from their own packages (`nxpm/share/app-icons`).
macro_rules! makers {
    ($($name:literal),*) => {
        &[$((
            $name,
            include_bytes!(concat!("../../../../../nxpm/share/app-icons/", $name, ".png")) as &[u8],
        )),*]
    };
}
const MAKERS: &[(&str, &[u8])] = makers!(
    "anytype",
    "audacity",
    "beekeeper",
    "bruno",
    "chatgpt",
    "cherry-studio",
    "claude",
    "ferdium",
    "freecad",
    "godot",
    "heroic",
    "jan",
    "joplin",
    "keepassxc",
    "localsend",
    "logseq",
    "moonlight",
    "musescore",
    "nextcloud",
    "obsidian",
    "orcaslicer",
    "pcsx2",
    "prism",
    "rpi-imager",
    "rustdesk",
    "shotcut",
    "telegram",
    "upscayl",
    "vscode",
    "zed",
    "zen"
);

/// The icon theme of Nodalix, which draws many apps in its own style.
const THEME: &str = "Nodalix-Icons";
/// How big an icon drawn from vectors is made: enough for the largest on a 2x screen.
const DRAWN: u32 = 208;
/// Flathub's picture of an app, for one the theme does not have and whose catalogue is not here.
const FLATHUB_ICONS: &str = "https://dl.flathub.org/repo/appstream/x86_64/icons/128x128";

/// A theme name is a file name and nothing else.
fn plain(name: &str) -> bool {
    !name.is_empty() && !name.contains('/') && !name.starts_with('.')
}

/// The icon theme chosen for the desktop; empty where there is no such setting.
fn desktop_theme() -> String {
    use gio::prelude::SettingsExt;
    const SCHEMA: &str = "org.gnome.desktop.interface";
    gio::SettingsSchemaSource::default()
        .and_then(|source| source.lookup(SCHEMA, true))
        .map(|_| gio::Settings::new(SCHEMA).string("icon-theme").to_string())
        .unwrap_or_default()
}

/// The theme to look in before `THEME`: the desktop's, when it is another drawing of Nodalix's
/// own apps, which holds only those.
fn style(chosen: &str) -> Option<&str> {
    let rest = chosen.strip_prefix(THEME)?;
    (rest.starts_with('-') && plain(chosen)).then_some(chosen)
}

/// Where the Nodalix theme keeps its drawing of an app.
pub fn nodalix_icon(name: &str) -> Option<PathBuf> {
    if !plain(name) {
        return None;
    }
    let chosen = desktop_theme();
    let roots = [glib::user_data_dir(), PathBuf::from("/usr/share")];
    for theme in [style(&chosen), Some(THEME)].into_iter().flatten() {
        for root in &roots {
            let folder = root.join("icons").join(theme).join("apps/scalable");
            let file = folder.join(format!("{name}.svg"));
            if file.is_file() {
                return Some(file);
            }
        }
    }
    None
}

/// The drawing as it can be rendered here, or nothing if it would come out wrong: letters need
/// fonts, which are not loaded, and a filter that is named but not there would hide its shape
/// (other renderers, the desktop's among them, just leave the filter out).
fn drawable(svg: &str) -> Option<String> {
    if svg.contains("<text") {
        return None;
    }
    let mut out = svg.to_string();
    for (at, _) in svg.match_indices("url(#") {
        let name = svg[at + 5..].split(')').next().unwrap_or("");
        if !svg.contains(&format!("id=\"{name}\"")) {
            out = out
                .replace(&format!("filter=\"url(#{name})\""), "")
                .replace(&format!("filter:url(#{name})"), "filter:none");
        }
    }
    Some(out)
}

/// Draws a vector icon at a size that stays sharp.
fn draw(svg: &[u8]) -> Option<Rgba> {
    use resvg::{tiny_skia, usvg};
    let svg = drawable(std::str::from_utf8(svg).ok()?)?;
    let tree =
        usvg::Tree::from_str(&svg, &usvg::Options::default(), &usvg::Resolvers::default()).ok()?;
    let mut canvas = tiny_skia::Pixmap::new(DRAWN, DRAWN)?;
    let size = tree.size();
    let scale = (DRAWN as f32 / size.width()).min(DRAWN as f32 / size.height());
    let centre = tiny_skia::Transform::from_translate(
        (DRAWN as f32 - size.width() * scale) / 2.0,
        (DRAWN as f32 - size.height() * scale) / 2.0,
    );
    resvg::render(&tree, centre.pre_scale(scale, scale), &mut canvas.as_mut());
    let pixels = canvas
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    Some(Rgba {
        size: [DRAWN as usize; 2],
        pixels,
    })
}

fn read(path: PathBuf) -> Option<Rgba> {
    let bytes = std::fs::read(&path).ok()?;
    if path.extension().is_some_and(|e| e == "svg") {
        draw(&bytes)
    } else {
        decode(&bytes)
    }
}

/// Where installed themes keep an app's icon: Nodalix's first, then the app's own.
fn theme_icon(name: &str) -> Option<PathBuf> {
    if !plain(name) {
        return None;
    }
    if let Some(found) = nodalix_icon(name) {
        return Some(found);
    }
    let data = glib::user_data_dir();
    let roots = [
        data.join("icons/hicolor"),
        data.join("flatpak/exports/share/icons/hicolor"),
        PathBuf::from("/var/lib/flatpak/exports/share/icons/hicolor"),
        PathBuf::from("/usr/share/icons/hicolor"),
    ];
    roots.iter().find_map(|root| {
        [
            "128x128", "256x256", "192x192", "512x512", "96x96", "64x64", "48x48",
        ]
        .iter()
        .map(|size| root.join(size).join("apps").join(format!("{name}.png")))
        .find(|p| p.is_file())
    })
}

#[derive(Default)]
pub struct Pictures {
    textures: HashMap<String, Option<TextureHandle>>,
    asked: HashSet<String>,
    /// Icons to be asked of the network once the page is drawn.
    wanted: Vec<String>,
}

fn texture(ctx: &ui::Context, key: &str, picture: Rgba) -> TextureHandle {
    let image = ui::ColorImage::from_rgba_unmultiplied(picture.size, &picture.pixels);
    ctx.load_texture(key, image, ui::TextureOptions::LINEAR)
}

impl Pictures {
    fn local(&mut self, ctx: &ui::Context, icon: &Icon) -> Option<TextureHandle> {
        let key = match icon {
            Icon::File(path) => path.to_string_lossy().into_owned(),
            Icon::Suite(name) => format!("suite:{name}"),
            Icon::Theme(name) => format!("theme:{name}"),
            Icon::None => return None,
        };
        self.cached(ctx, &key, || match icon {
            Icon::File(path) => read(path.clone()),
            Icon::Suite(name) => SUITE
                .iter()
                .chain(MAKERS)
                .find(|(n, _)| n == name)
                .and_then(|(_, bytes)| decode(bytes)),
            Icon::Theme(name) => theme_icon(name).and_then(read),
            Icon::None => None,
        })
    }

    fn cached(
        &mut self,
        ctx: &ui::Context,
        key: &str,
        load: impl FnOnce() -> Option<Rgba>,
    ) -> Option<TextureHandle> {
        if let Some(found) = self.textures.get(key) {
            return found.clone();
        }
        let loaded = load().map(|picture| texture(ctx, key, picture));
        self.textures.insert(key.to_string(), loaded.clone());
        loaded
    }

    /// The app's picture: Nodalix's drawing of it, its own, or Flathub's.
    fn of(&mut self, ctx: &ui::Context, app: &App) -> Option<TextureHandle> {
        for name in app.theme_names() {
            let key = format!("nodalix:{name}");
            if let Some(found) = self.cached(ctx, &key, || nodalix_icon(&name).and_then(read)) {
                return Some(found);
            }
        }
        if let Some(found) = self.local(ctx, &app.icon) {
            return Some(found);
        }
        if app.source() != Source::Flatpak || !plain(&app.app_id) {
            return None;
        }
        let address = format!("{FLATHUB_ICONS}/{}.png", app.app_id);
        if !self.textures.contains_key(&address) && self.asked.insert(address.clone()) {
            self.wanted.push(address.clone());
        }
        self.textures.get(&address).cloned().flatten()
    }

    /// The icons the last page needed from the network.
    pub fn take_wanted(&mut self) -> Vec<String> {
        std::mem::take(&mut self.wanted)
    }

    /// Draws the app's icon in `rect`: its own, or its initial on a tile of its colour.
    pub fn icon(&mut self, ui: &Ui, look: &Look, rect: Rect, app: &App) {
        // A long page only draws the icons that are in sight, as it is scrolled to them.
        if !ui.is_rect_visible(rect) {
            return;
        }
        if let Some(found) = self.of(ui.ctx(), app) {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().image(found.id(), rect, uv, Color32::WHITE);
            return;
        }
        let corner = CornerRadius::same((rect.width() * 0.22) as u8);
        if !app.command.is_empty() {
            // A program without a window: the terminal it runs in.
            ui.painter()
                .rect_filled(rect, corner, look.ink().gamma_multiply(0.86));
            let glyph = Rect::from_center_size(rect.center(), rect.size() * 0.55);
            let ink = look.color(look.palette.surface_overlay);
            nodalix_nui::widgets::icon(ui, glyph, "terminal", ink);
            return;
        }
        ui.painter().rect_filled(rect, corner, tile(&app.name));
        let initial: String = app
            .name
            .chars()
            .take(1)
            .flat_map(char::to_uppercase)
            .collect();
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            initial,
            look.strong(rect.height() * 0.42),
            Color32::WHITE,
        );
    }

    /// A picture from the network, when it has arrived; asked for through `ask` the first time.
    pub fn remote(&mut self, address: &str, ask: impl FnOnce(String)) -> Option<&TextureHandle> {
        if !self.textures.contains_key(address) && self.asked.insert(address.to_string()) {
            ask(address.to_string());
        }
        self.textures.get(address).and_then(Option::as_ref)
    }

    pub fn failed(&self, address: &str) -> bool {
        matches!(self.textures.get(address), Some(None))
    }

    pub fn arrived(&mut self, ctx: &ui::Context, address: String, picture: Option<Rgba>) {
        let loaded = picture.map(|p| texture(ctx, &address, p));
        self.textures.insert(address, loaded);
    }
}

/// A steady colour for a name, dark enough for a white letter.
fn tile(name: &str) -> Color32 {
    let hash = name
        .bytes()
        .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
    const COLORS: [(u8, u8, u8); 8] = [
        (53, 109, 214),
        (132, 76, 196),
        (189, 68, 122),
        (196, 84, 57),
        (168, 118, 20),
        (46, 134, 84),
        (23, 128, 140),
        (92, 100, 118),
    ];
    let (r, g, b) = COLORS[hash as usize % COLORS.len()];
    Color32::from_rgb(r, g, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vector_icon_is_drawn_to_size() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="#ff0000"/></svg>"##;
        let picture = draw(svg).unwrap();
        assert_eq!(picture.size, [208, 208]);
        assert_eq!(picture.pixels[..4], [255, 0, 0, 255]);
        assert!(draw(b"not a drawing").is_none());
        // A theme drawing that names a filter it lost still shows its shape; one with letters
        // gives way to the app's own picture.
        let lost = br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="#ff0000" filter="url(#gone)"/></svg>"##;
        assert_eq!(draw(lost).unwrap().pixels[..4], [255, 0, 0, 255]);
        let lettered = br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><text x="0" y="12">C</text></svg>"##;
        assert!(draw(lettered).is_none());
        assert!(nodalix_icon("../etc/passwd").is_none());
    }

    #[test]
    fn only_another_drawing_of_nodalix_comes_before_its_theme() {
        assert_eq!(style("Nodalix-Icons-Flat"), Some("Nodalix-Icons-Flat"));
        assert_eq!(style("Nodalix-Icons"), None);
        assert_eq!(style("Nodalix-IconsCopy"), None);
        assert_eq!(style("Adwaita"), None);
        assert_eq!(style("Nodalix-Icons-/../x"), None);
    }

    #[test]
    fn every_suite_icon_decodes() {
        for (name, bytes) in SUITE.iter().chain(MAKERS) {
            assert!(decode(bytes).is_some(), "{name}");
        }
    }
}
