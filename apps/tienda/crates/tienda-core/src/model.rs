//! One shape for an app, wherever it comes from.

use std::path::PathBuf;
use std::sync::Arc;

/// Where an app comes from.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Source {
    /// The Nodalia suite, from its GitHub releases.
    Nodalia,
    /// Another maker's official package, such as Claude.
    Vendor,
    /// An AppImage or binary its makers publish with their releases.
    Release,
    /// Flathub, or another Flatpak remote.
    Flatpak,
    /// An official package of the system.
    System,
    /// An AppImage or Debian package the person added.
    AppImage,
    /// A site as an app of Brújula.
    Web,
    /// A terminal tool or system program from the official repositories.
    Tool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Category {
    Internet,
    Office,
    Graphics,
    AudioVideo,
    Development,
    Games,
    Science,
    Utility,
}

impl Category {
    pub const ALL: [Category; 8] = [
        Category::Internet,
        Category::Office,
        Category::Graphics,
        Category::AudioVideo,
        Category::Development,
        Category::Games,
        Category::Science,
        Category::Utility,
    ];

    /// The category of the freedesktop menu specification, or the one of our own catalogues.
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "Network" | "internet" => Category::Internet,
            "Office" | "office" => Category::Office,
            "Graphics" | "graphics" => Category::Graphics,
            "AudioVideo" | "Audio" | "Video" | "audiovideo" => Category::AudioVideo,
            "Development" | "development" => Category::Development,
            "Game" | "games" => Category::Games,
            "Science" | "Education" | "science" => Category::Science,
            "Utility" | "System" | "utility" => Category::Utility,
            _ => return None,
        })
    }
}

/// Where the picture of an app is.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub enum Icon {
    File(PathBuf),
    /// One of the suite's icons shipped with the Store, by its id.
    Suite(String),
    /// A name of the icon theme.
    Theme(String),
    #[default]
    None,
}

/// A piece of a long description.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Block {
    Paragraph(String),
    Item(String),
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Shot {
    /// A picture around 750 pixels wide, for the carousel.
    pub thumbnail: String,
    pub full: String,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Release {
    pub version: String,
    /// Unix time, 0 when unknown.
    pub timestamp: i64,
    pub notes: Vec<Block>,
}

/// What the page of an app says, when a source knows it.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Info {
    pub description: Vec<Block>,
    pub developer: String,
    pub license: String,
    pub homepage: String,
    /// Where the developer takes donations.
    pub donation: String,
    pub screenshots: Vec<Shot>,
    pub releases: Vec<Release>,
    pub keywords: Vec<String>,
}

/// Makers' apps the theme knows by another name than the Store does.
const THEME_NAMES: &[(&str, &str)] = &[
    ("beekeeper", "beekeeper-studio"),
    ("prism", "prismlauncher"),
    ("rustdesk", "com.rustdesk.RustDesk"),
    ("shotcut", "org.shotcut.Shotcut"),
    ("upscayl", "org.upscayl.Upscayl"),
    ("vscode", "visual-studio-code"),
    ("zed", "dev.zed.Zed"),
    ("zen", "app.zen_browser.zen"),
];

#[derive(Clone, Debug, Default)]
pub struct App {
    /// The id NXPM knows it by, or `web:<id>`.
    pub id: String,
    /// The AppStream or desktop id, to open it.
    pub app_id: String,
    pub name: String,
    pub summary: String,
    pub source: Option<Source>,
    pub installed: bool,
    pub update: bool,
    pub version: String,
    pub available: String,
    pub size: u64,
    pub icon: Icon,
    pub categories: Vec<Category>,
    /// Said on the page, such as that the maker does not support this system.
    pub note: String,
    /// Who publishes it, when it is not said by `info`.
    pub maker: String,
    /// What is typed in a terminal to run it; empty for apps with windows.
    pub command: String,
    /// The group it goes in, on a page of groups.
    pub group: String,
    /// What else the icon theme may call it.
    pub alias: Option<String>,
    /// One of the well-known apps the Store offers by name.
    pub popular: bool,
    /// Its maker has not published anything to install yet.
    pub unpublished: bool,
    pub info: Option<Arc<Info>>,
}

impl App {
    pub fn source(&self) -> Source {
        self.source.unwrap_or(Source::System)
    }

    /// What the icon theme may call it, best first. Nodalix draws many apps in its own style,
    /// and that picture is preferred to the maker's.
    pub fn theme_names(&self) -> Vec<String> {
        let slug = self.id.split_once(':').map_or("", |(_, s)| s);
        let mut names = Vec::new();
        match self.source() {
            Source::Flatpak => names.push(self.app_id.clone()),
            // The suite's are named as their desktop entries: `dev.danielmiguelt.Letra`.
            Source::Nodalia => {
                let mut letters = slug.chars();
                if let Some(first) = letters.next() {
                    let rest = letters.as_str();
                    names.push(format!(
                        "dev.danielmiguelt.{}{rest}",
                        first.to_ascii_uppercase()
                    ));
                }
            }
            // A terminal program is shown by its command.
            Source::Vendor | Source::Release if self.command.is_empty() => {
                let known = THEME_NAMES.iter().find(|(s, _)| *s == slug);
                names.push(known.map_or(slug, |(_, name)| name).to_string());
            }
            _ => {}
        }
        names.extend(self.alias.clone());
        names.retain(|n| !n.is_empty());
        names
    }

    pub fn developer(&self) -> &str {
        match &self.info {
            Some(info) if !info.developer.is_empty() => &info.developer,
            _ => &self.maker,
        }
    }
}
