//! Where the desktop's icon theme keeps an icon, as the freedesktop icon theme specification
//! says: the chosen theme, then those it inherits from, then `hicolor` and the pixmaps folder.

use std::path::{Path, PathBuf};

/// The packaged Nodalix Cristal theme. Plano is a separate, opt-in overlay.
const GLASS: &str = "Nodalix-Icons";

/// One folder a theme lists in its `index.theme`.
#[derive(Debug, Clone, PartialEq)]
struct Folder {
    path: String,
    size: u32,
    min: u32,
    max: u32,
}

impl Folder {
    /// How far the folder's icons are from `size`; nothing is zero.
    fn distance(&self, size: u32) -> u32 {
        if size < self.min {
            self.min - size
        } else {
            size.saturating_sub(self.max)
        }
    }
}

#[derive(Debug, Default)]
struct Theme {
    folders: Vec<Folder>,
    inherits: Vec<String>,
}

fn parse(index: &str) -> Theme {
    let file = glib::KeyFile::new();
    if file
        .load_from_data(index, glib::KeyFileFlags::NONE)
        .is_err()
    {
        return Theme::default();
    }
    let list = |group: &str, key: &str| -> Vec<String> {
        file.string(group, key)
            .map(|v| {
                v.split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    };
    let number = |group: &str, key: &str| file.integer(group, key).ok().map(|n| n.max(0) as u32);
    let mut folders = Vec::new();
    let mut names = list("Icon Theme", "Directories");
    names.extend(list("Icon Theme", "ScaledDirectories"));
    for name in names {
        let size = number(&name, "Size").unwrap_or(48);
        let kind = file.string(&name, "Type").map(|s| s.to_string());
        let (min, max) = match kind.as_deref() {
            Ok("Scalable") => (
                number(&name, "MinSize").unwrap_or(size),
                number(&name, "MaxSize").unwrap_or(size),
            ),
            Ok("Fixed") => (size, size),
            // The default is "Threshold".
            _ => {
                let by = number(&name, "Threshold").unwrap_or(2);
                (size.saturating_sub(by), size + by)
            }
        };
        let scale = number(&name, "Scale").unwrap_or(1).max(1);
        folders.push(Folder {
            path: name,
            size: size.saturating_mul(scale),
            min: min.saturating_mul(scale),
            max: max.saturating_mul(scale),
        });
    }
    Theme {
        folders,
        inherits: list("Icon Theme", "Inherits"),
    }
}

/// The folders that hold icon themes, the person's own first.
pub fn roots() -> Vec<PathBuf> {
    let mut roots = vec![
        glib::user_data_dir().join("icons"),
        glib::home_dir().join(".icons"),
    ];
    roots.extend(glib::system_data_dirs().iter().map(|d| d.join("icons")));
    roots.push(glib::user_data_dir().join("flatpak/exports/share/icons"));
    roots.push(PathBuf::from("/var/lib/flatpak/exports/share/icons"));
    roots.dedup();
    roots
}

/// The themes to look through, in order, each with its folders.
pub struct Lookup {
    roots: Vec<PathBuf>,
    pixmaps: PathBuf,
    themes: Vec<(String, Vec<Folder>)>,
}

impl Lookup {
    pub fn new(theme: &str, roots: Vec<PathBuf>) -> Self {
        let mut themes: Vec<(String, Vec<Folder>)> = Vec::new();
        let mut wanted = vec![theme.to_string()];
        let mut at = 0;
        while at < wanted.len() {
            let name = wanted[at].clone();
            at += 1;
            let index = roots
                .iter()
                .find_map(|r| std::fs::read_to_string(r.join(&name).join("index.theme")).ok());
            if let Some(index) = index {
                let theme = parse(&index);
                for parent in theme.inherits {
                    if parent != "hicolor" && !wanted.contains(&parent) {
                        wanted.push(parent);
                    }
                }
                themes.push((name, theme.folders));
            } else if name.starts_with("Nodalix-Icons-") && !wanted.iter().any(|id| id == GLASS) {
                // A missing overlay must not hide the rest of the system artwork.
                wanted.push(GLASS.to_owned());
            }
            if at == wanted.len() && !wanted.iter().any(|w| w == "hicolor") {
                wanted.push("hicolor".to_string());
            }
        }
        Self {
            roots,
            pixmaps: PathBuf::from("/usr/share/pixmaps"),
            themes,
        }
    }

    /// The file of the icon called `name`, the closest there is to `size` pixels.
    pub fn find(&self, name: &str, size: u32) -> Option<PathBuf> {
        if name.is_empty() || name.contains('/') || name.starts_with('.') {
            return None;
        }
        let files = [format!("{name}.svg"), format!("{name}.png")];
        for (theme, folders) in &self.themes {
            let mut best: Option<(u32, u32, PathBuf)> = None;
            for folder in folders {
                // Closest first; among equals the larger, which only has to shrink.
                let rank = (folder.distance(size), u32::MAX - folder.size);
                if best.as_ref().is_some_and(|b| (b.0, b.1) <= rank) {
                    continue;
                }
                let found = self.roots.iter().find_map(|root| {
                    let dir = root.join(theme).join(&folder.path);
                    files.iter().map(|f| dir.join(f)).find(|p| p.is_file())
                });
                if let Some(found) = found {
                    best = Some((rank.0, rank.1, found));
                }
            }
            if let Some((_, _, found)) = best {
                return Some(found);
            }
        }
        files
            .iter()
            .map(|f| self.pixmaps.join(f))
            .find(|p| p.is_file())
    }
}

pub(crate) fn settings() -> Option<gio::Settings> {
    const SCHEMA: &str = "org.gnome.desktop.interface";
    gio::SettingsSchemaSource::default()
        .and_then(|s| s.lookup(SCHEMA, true))
        .filter(|schema| schema.has_key("icon-theme"))
        .map(|_| gio::Settings::new(SCHEMA))
}

pub(crate) fn name(settings: Option<&gio::Settings>, roots: &[PathBuf]) -> String {
    use gio::prelude::SettingsExt;
    if let Some(chosen) = settings
        .map(|s| s.string("icon-theme"))
        .filter(|id| !id.trim().is_empty())
    {
        return chosen.to_string();
    }
    if roots
        .iter()
        .any(|root| root.join(GLASS).join("index.theme").is_file())
    {
        GLASS.to_owned()
    } else {
        "hicolor".to_owned()
    }
}

/// Honour the desktop selection. Without settings prefer the OS theme where installed.
pub fn chosen() -> String {
    name(settings().as_ref(), &roots())
}

/// `true` for a name that is a file of its own, as desktop entries may give.
pub(crate) fn is_path(name: &str) -> bool {
    Path::new(name).is_absolute()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, file: &str, text: &str) {
        let path = root.join(file);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("folders");
        std::fs::write(path, text).expect("written");
    }

    #[test]
    fn a_large_scale_does_not_wrap_or_stop_the_icon_thread() {
        let theme = parse("[Icon Theme]\nDirectories=apps\n[apps]\nSize=65536\nScale=65537\n");
        assert_eq!(theme.folders[0].size, u32::MAX);
        assert_eq!(theme.folders[0].max, u32::MAX);
    }

    #[test]
    fn absent_settings_use_glass_but_an_explicit_flat_overlay_still_wins() {
        let root = std::env::temp_dir().join(format!("nodalix-glass-apps-{}", std::process::id()));
        let roots = vec![root.clone()];
        let app = "apps/scalable/os.nodalix.Editor.svg";
        let flat = "Nodalix-Icons-Flat";
        for (style, parents) in [
            (GLASS, "Adwaita,hicolor"),
            (flat, "Nodalix-Icons,Adwaita,hicolor"),
        ] {
            write(
                &root,
                &format!("{style}/index.theme"),
                &format!(
                    "[Icon Theme]\nInherits={parents}\nDirectories=apps/scalable\n[apps/scalable]\nSize=64\n"
                ),
            );
            write(&root, &format!("{style}/{app}"), style);
        }
        let icon = |style: &str| Lookup::new(style, roots.clone()).find("os.nodalix.Editor", 64);
        assert_eq!(name(None, &roots), GLASS);
        assert_eq!(icon(&name(None, &roots)), Some(root.join(GLASS).join(app)));
        assert_eq!(icon(flat), Some(root.join(flat).join(app)));
        assert_eq!(
            icon("Nodalix-Icons-Missing"),
            Some(root.join(GLASS).join(app))
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_theme_comes_first_then_what_it_inherits_then_hicolor() {
        let root = std::env::temp_dir().join(format!("nodalix-icons-{}", std::process::id()));
        write(
            &root,
            "Mine/index.theme",
            "[Icon Theme]\nDirectories=apps/scalable\nInherits=Base\n\
             [apps/scalable]\nSize=64\nMinSize=16\nMaxSize=256\nType=Scalable\n",
        );
        write(
            &root,
            "Base/index.theme",
            "[Icon Theme]\nDirectories=32x32/apps\n[32x32/apps]\nSize=32\nType=Fixed\n",
        );
        write(
            &root,
            "hicolor/index.theme",
            "[Icon Theme]\nDirectories=48x48/apps,128x128/apps\n\
             [48x48/apps]\nSize=48\n[128x128/apps]\nSize=128\n",
        );
        write(&root, "Mine/apps/scalable/one.svg", "a");
        write(&root, "Base/32x32/apps/one.png", "b");
        write(&root, "Base/32x32/apps/two.png", "c");
        write(&root, "hicolor/48x48/apps/three.png", "d");
        write(&root, "hicolor/128x128/apps/three.png", "e");
        let lookup = Lookup::new("Mine", vec![root.clone()]);
        assert_eq!(
            lookup.find("one", 32),
            Some(root.join("Mine/apps/scalable/one.svg"))
        );
        assert_eq!(
            lookup.find("two", 32),
            Some(root.join("Base/32x32/apps/two.png"))
        );
        assert_eq!(
            lookup.find("three", 40),
            Some(root.join("hicolor/48x48/apps/three.png"))
        );
        assert_eq!(
            lookup.find("three", 96),
            Some(root.join("hicolor/128x128/apps/three.png"))
        );
        assert_eq!(lookup.find("four", 32), None);
        assert_eq!(lookup.find("../one", 32), None);
        let _ = std::fs::remove_dir_all(root);
    }
}
