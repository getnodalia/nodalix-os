//! Icons and screenshots as textures, each decoded or asked for once.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use nodalix_nui::theme::Look;
use nodalix_nui::ui::{self, pos2, Align2, Color32, CornerRadius, Rect, TextureHandle, Ui};
use tienda_core::model::{App, Icon};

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

/// Where installed themes keep an app's icon.
fn theme_icon(name: &str) -> Option<PathBuf> {
    if name.is_empty() || name.contains('/') || name.starts_with('.') {
        return None;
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
        if let Some(found) = self.textures.get(&key) {
            return found.clone();
        }
        let bytes = match icon {
            Icon::File(path) => std::fs::read(path).ok(),
            Icon::Suite(name) => SUITE
                .iter()
                .chain(MAKERS)
                .find(|(n, _)| n == name)
                .map(|(_, bytes)| bytes.to_vec()),
            Icon::Theme(name) => theme_icon(name).and_then(|p| std::fs::read(p).ok()),
            Icon::None => None,
        };
        let loaded = bytes
            .and_then(|b| decode(&b))
            .map(|picture| texture(ctx, &key, picture));
        self.textures.insert(key, loaded.clone());
        loaded
    }

    /// Draws the app's icon in `rect`: its own, or its initial on a tile of its colour.
    pub fn icon(&mut self, ui: &Ui, look: &Look, rect: Rect, app: &App) {
        if let Some(found) = self.local(ui.ctx(), &app.icon) {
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
    fn every_suite_icon_decodes() {
        for (name, bytes) in SUITE.iter().chain(MAKERS) {
            assert!(decode(bytes).is_some(), "{name}");
        }
    }
}
