//! Every app of every source in one list, merged, searched and sorted.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::appstream::Component;
use crate::model::{App, Category, Icon, Source};
use crate::popular;

/// A package as NXPM answers it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub source: String,
    pub summary: String,
    pub version: String,
    pub available_version: String,
    pub kind: String,
    pub installed: bool,
    pub update: bool,
    pub appstream_id: String,
    pub icon_name: String,
    pub size: u64,
    pub unpublished: bool,
}

/// What a catalogue of our own says about an app beyond what NXPM lists.
#[derive(Clone, Debug, Default)]
pub struct Extra {
    pub categories: Vec<Category>,
    pub maker: String,
    pub note: String,
    pub command: String,
    pub group: String,
}

/// The groups of the tools page, in the order shown.
pub const GROUPS: [&str; 6] = ["ai", "code", "terminal", "containers", "media", "network"];

/// The groups of the page of AppImages and binaries, in the order shown.
pub const DIRECT_GROUPS: [&str; 7] = ["ai", "work", "chat", "dev", "create", "games", "tools"];

/// The catalogue of our own (`nodalia-apps.json`, `vendor-apps.json`, `release-apps.json`,
/// `tools.json`), by NXPM id.
pub fn extras(json: &str, source: &str) -> HashMap<String, Extra> {
    let data: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    let list = if source == "tool" { "tools" } else { "apps" };
    let Some(apps) = data[list].as_array() else {
        return HashMap::new();
    };
    apps.iter()
        .filter_map(|app| {
            let slug = app["id"].as_str()?;
            let categories = app["category"]
                .as_str()
                .and_then(Category::parse)
                .into_iter()
                .collect();
            let extra = Extra {
                categories,
                maker: app["vendor"]
                    .as_str()
                    .unwrap_or(if source == "nodalia" { "Nodalia" } else { "" })
                    .to_string(),
                note: app["note"].as_str().unwrap_or("").to_string(),
                command: app["command"].as_str().unwrap_or("").to_string(),
                group: app["group"].as_str().unwrap_or("").to_string(),
            };
            Some((format!("{source}:{slug}"), extra))
        })
        .collect()
}

fn source_of(name: &str) -> Source {
    match name {
        "nodalia" => Source::Nodalia,
        "vendor" => Source::Vendor,
        "release" => Source::Release,
        "flatpak" => Source::Flatpak,
        "appimage" => Source::AppImage,
        "tool" => Source::Tool,
        _ => Source::System,
    }
}

/// The app an NXPM row describes.
pub fn from_row(row: &Row, extra: Option<&Extra>) -> App {
    let source = source_of(&row.source);
    let slug = row.id.split_once(':').map_or("", |(_, s)| s);
    let icon = match source {
        Source::Nodalia => Icon::Suite(slug.to_string()),
        // An installed one has the icon its maker ships.
        Source::Vendor if row.icon_name.starts_with('/') => {
            Icon::File(PathBuf::from(&row.icon_name))
        }
        // Their icons come with the Store, taken from their own packages.
        Source::Vendor | Source::Release => Icon::Suite(slug.to_string()),
        Source::Tool => Icon::None,
        _ if !row.icon_name.is_empty() => Icon::Theme(row.icon_name.clone()),
        _ => Icon::None,
    };
    let app_id = match source {
        Source::Flatpak => row.appstream_id.clone(),
        _ => row.icon_name.clone(),
    };
    let extra = extra.cloned().unwrap_or_default();
    // A terminal program has no icon of its own: its command stands for it.
    let icon = match icon {
        Icon::Suite(_) if source == Source::Vendor && !extra.command.is_empty() => Icon::None,
        other => other,
    };
    App {
        id: row.id.clone(),
        app_id,
        name: row.name.clone(),
        summary: row.summary.clone(),
        source: Some(source),
        installed: row.installed,
        update: row.update,
        version: row.version.clone(),
        available: row.available_version.clone(),
        size: row.size,
        icon,
        categories: extra.categories,
        note: extra.note,
        maker: extra.maker,
        command: extra.command,
        group: extra.group,
        alias: None,
        popular: false,
        unpublished: row.unpublished,
        info: None,
    }
}

/// The app of a Flathub component, not installed.
pub fn from_component(component: Component, icons: &Path) -> App {
    let icon = if component.icon.is_empty() {
        Icon::None
    } else {
        Icon::File(icons.join(&component.icon))
    };
    App {
        id: format!("flatpak:user:{}", component.bundle),
        app_id: component.id.trim_end_matches(".desktop").to_string(),
        name: component.name,
        summary: component.summary,
        source: Some(Source::Flatpak),
        categories: component.categories,
        icon,
        version: component
            .info
            .releases
            .first()
            .map(|r| r.version.clone())
            .unwrap_or_default(),
        info: Some(Arc::new(component.info)),
        ..App::default()
    }
}

/// The apps of every source. Flathub's are kept apart from what NXPM said, so that a new answer
/// from NXPM does not read Flathub's catalogue again.
#[derive(Default)]
pub struct Catalog {
    flathub: Vec<App>,
    popular: Vec<App>,
    own: Vec<App>,
    installed: Vec<Row>,
    updates: Vec<Row>,
    extras: HashMap<String, Extra>,
    web: Vec<App>,
    apps: Vec<App>,
    by_id: HashMap<String, usize>,
}

impl Catalog {
    pub fn set_flathub(&mut self, components: Vec<Component>, icons: PathBuf) {
        self.flathub = components
            .into_iter()
            .map(|c| from_component(c, &icons))
            .collect();
        self.merge();
    }

    /// The well-known apps offered by name, with or without Flathub's catalogue.
    pub fn set_popular(&mut self, popular: Vec<App>) {
        self.popular = popular;
        self.merge();
    }

    pub fn set_extras(&mut self, extras: HashMap<String, Extra>) {
        self.extras = extras;
    }

    /// What NXPM answers: our own catalogues, what is installed and what has an update.
    pub fn set_state(&mut self, listed: Vec<Row>, installed: Vec<Row>, updates: Vec<Row>) {
        self.own = listed
            .iter()
            .map(|row| from_row(row, self.extras.get(&row.id)))
            .collect();
        self.installed = installed;
        self.updates = updates;
        self.merge();
    }

    pub fn set_web(&mut self, web: Vec<App>) {
        self.web = web;
        self.merge();
    }

    fn merge(&mut self) {
        let mut apps: Vec<App> = Vec::with_capacity(self.flathub.len() + self.own.len() + 64);
        apps.extend(self.own.iter().cloned());
        apps.extend(self.web.iter().cloned());
        apps.extend(self.flathub.iter().cloned());
        // Flathub's catalogue says more about an app than our list does: it wins, and our list
        // only says which group it is in.
        let listed: HashMap<String, usize> = apps
            .iter()
            .enumerate()
            .filter(|(_, a)| a.source == Some(Source::Flatpak))
            .map(|(at, a)| (a.app_id.clone(), at))
            .collect();
        for known in &self.popular {
            match listed.get(&known.app_id) {
                Some(&at) => {
                    let app = &mut apps[at];
                    app.popular = true;
                    app.group = known.group.clone();
                    app.alias = known.alias.clone();
                    if app.categories.is_empty() {
                        app.categories = known.categories.clone();
                    }
                }
                None => apps.push(known.clone()),
            }
        }
        let mut by_id: HashMap<String, usize> = HashMap::new();
        // Flathub apps also answer by their AppStream id, which is what an installed copy has.
        let mut by_app: HashMap<String, usize> = HashMap::new();
        for (at, app) in apps.iter().enumerate() {
            by_id.insert(app.id.clone(), at);
            if app.source == Some(Source::Flatpak) {
                by_app.insert(app.app_id.clone(), at);
            }
        }
        for row in &self.installed {
            // Official packages are too many and belong to the system; runtimes are not apps.
            if row.source == "pacman" || row.kind == "runtime" {
                continue;
            }
            let at = by_id.get(&row.id).copied().or_else(|| {
                (row.source == "flatpak")
                    .then(|| by_app.get(&row.appstream_id).copied())
                    .flatten()
            });
            match at {
                Some(at) => {
                    let app = &mut apps[at];
                    // The installed copy may be in the system installation: keep its id.
                    by_id.remove(&app.id);
                    app.id = row.id.clone();
                    by_id.insert(app.id.clone(), at);
                    app.installed = true;
                    app.version = row.version.clone();
                }
                None => {
                    let app = from_row(row, self.extras.get(&row.id));
                    by_id.insert(app.id.clone(), apps.len());
                    apps.push(app);
                }
            }
        }
        for row in &self.updates {
            if let Some(&at) = by_id.get(&row.id) {
                apps[at].update = true;
                if !row.available_version.is_empty() {
                    apps[at].available = row.available_version.clone();
                }
            }
        }
        self.apps = apps;
        self.by_id = by_id;
    }

    pub fn apps(&self) -> &[App] {
        &self.apps
    }

    pub fn get(&self, id: &str) -> Option<&App> {
        self.by_id.get(id).map(|&at| &self.apps[at])
    }

    /// The app with this AppStream or desktop id, or this address for a web app.
    pub fn by_app_id(&self, app_id: &str) -> Option<&App> {
        self.apps.iter().find(|a| a.app_id == app_id)
    }

    pub fn flathub_size(&self) -> usize {
        self.flathub.len()
    }

    pub fn of_source(&self, source: Source) -> Vec<&App> {
        self.apps.iter().filter(|a| a.source() == source).collect()
    }

    /// Apps with windows that come from their makers, as their own packages, AppImages or
    /// binaries, by group.
    pub fn direct(&self) -> Vec<&App> {
        let mut found: Vec<&App> = self
            .apps
            .iter()
            .filter(|a| {
                matches!(a.source(), Source::Vendor | Source::Release) && a.command.is_empty()
            })
            .collect();
        found.sort_by_key(|a| {
            DIRECT_GROUPS
                .iter()
                .position(|g| *g == a.group)
                .unwrap_or(DIRECT_GROUPS.len())
        });
        found
    }

    /// The well-known apps, by group, in our list's order.
    pub fn popular(&self) -> Vec<&App> {
        let order: HashMap<&str, usize> = self
            .popular
            .iter()
            .enumerate()
            .map(|(at, a)| (a.app_id.as_str(), at))
            .collect();
        let mut found: Vec<&App> = self.apps.iter().filter(|a| a.popular).collect();
        found.sort_by_key(|a| {
            (
                popular::GROUPS
                    .iter()
                    .position(|g| *g == a.group)
                    .unwrap_or(popular::GROUPS.len()),
                order.get(a.app_id.as_str()).copied(),
            )
        });
        found
    }

    /// Programs that are run from a terminal, by group, in the catalogue's order.
    pub fn tools(&self) -> Vec<&App> {
        let mut found: Vec<&App> = self.apps.iter().filter(|a| !a.command.is_empty()).collect();
        found.sort_by_key(|a| {
            GROUPS
                .iter()
                .position(|g| *g == a.group)
                .unwrap_or(GROUPS.len())
        });
        found
    }

    /// Installed apps, by name.
    pub fn installed_apps(&self) -> Vec<&App> {
        let mut found: Vec<&App> = self.apps.iter().filter(|a| a.installed).collect();
        found.sort_by_key(|a| fold(&a.name));
        found
    }

    /// Apps with an update; official packages are updated together and counted apart.
    pub fn app_updates(&self) -> Vec<&App> {
        let mut found: Vec<&App> = self
            .apps
            .iter()
            .filter(|a| a.update && a.source() != Source::System)
            .collect();
        found.sort_by_key(|a| (a.source() != Source::Nodalia, fold(&a.name)));
        found
    }

    pub fn system_updates(&self) -> usize {
        self.updates.iter().filter(|r| r.source == "pacman").count()
    }

    /// A category: our own apps first, then the best known of Flathub, then by name.
    pub fn category(&self, category: Category) -> Vec<&App> {
        let mut found: Vec<&App> = self
            .apps
            .iter()
            .filter(|a| a.categories.contains(&category))
            .collect();
        found.sort_by_key(|a| (order(a), popularity(&a.app_id), !a.popular, fold(&a.name)));
        found
    }

    /// Apps matching every word of `query`, best first.
    pub fn search(&self, query: &str) -> Vec<&App> {
        let query = fold(query.trim());
        let words: Vec<&str> = query.split_whitespace().collect();
        if words.is_empty() {
            return Vec::new();
        }
        let mut found: Vec<(u32, &App)> = self
            .apps
            .iter()
            .filter_map(|app| score(app, &query, &words).map(|s| (s, app)))
            .collect();
        found.sort_by_key(|(s, app)| {
            (
                std::cmp::Reverse(*s),
                order(app),
                popularity(&app.app_id),
                !app.popular,
                fold(&app.name),
            )
        });
        found.into_iter().map(|(_, app)| app).collect()
    }
}

fn order(app: &App) -> u8 {
    match app.source() {
        Source::Nodalia => 0,
        Source::Vendor | Source::Release | Source::Tool => 1,
        _ => 2,
    }
}

/// Lower case without accents, so that "brujula" finds "Brújula".
pub fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}

fn score(app: &App, query: &str, words: &[&str]) -> Option<u32> {
    let name = fold(&app.name);
    let summary = fold(&app.summary);
    let id = app.app_id.to_lowercase();
    let maker = fold(app.developer());
    let mut total = if name == query {
        1000
    } else if name.starts_with(query) {
        500
    } else if name.split_whitespace().any(|w| w.starts_with(query)) {
        300
    } else if !app.command.is_empty() && app.command == query {
        // Someone who types a command means that program.
        800
    } else {
        0
    };
    for word in words {
        // One or two letters are inside almost every address and sentence: there only the
        // name counts.
        let telling = word.chars().count() > 2;
        total += if name.contains(word) || app.command == *word {
            100
        } else if telling && (id.contains(word) || maker.contains(word)) {
            40
        } else if telling && summary.contains(word) {
            30
        } else if app
            .info
            .as_ref()
            .is_some_and(|i| i.keywords.iter().any(|k| fold(k).starts_with(word)))
        {
            20
        } else {
            return None;
        };
    }
    Some(total)
}

/// Well-known apps of Flathub, offered first: the Discover page and the top of each category.
pub const PICKS: &[&str] = &[
    "org.mozilla.firefox",
    "org.libreoffice.LibreOffice",
    "org.videolan.VLC",
    "org.gimp.GIMP",
    "com.spotify.Client",
    "com.valvesoftware.Steam",
    "com.discordapp.Discord",
    "org.telegram.desktop",
    "com.obsproject.Studio",
    "org.blender.Blender",
    "org.kde.krita",
    "org.inkscape.Inkscape",
    "md.obsidian.Obsidian",
    "com.visualstudio.code",
    "com.heroicgameslauncher.hgl",
    "net.lutris.Lutris",
    "org.audacityteam.Audacity",
    "org.kde.kdenlive",
    "com.slack.Slack",
    "us.zoom.Zoom",
    "org.thunderbird.Thunderbird",
    "com.usebottles.bottles",
    "com.github.tchx84.Flatseal",
    "org.onlyoffice.desktopeditors",
];

fn popularity(app_id: &str) -> usize {
    PICKS
        .iter()
        .position(|p| *p == app_id)
        .unwrap_or(PICKS.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Info;

    fn component(id: &str, name: &str, summary: &str) -> Component {
        Component {
            id: id.into(),
            name: name.into(),
            summary: summary.into(),
            categories: vec![Category::Internet],
            bundle: format!("app/{id}/x86_64/stable"),
            info: Info {
                keywords: vec!["browser".into()],
                ..Info::default()
            },
            ..Component::default()
        }
    }

    fn row(id: &str, name: &str) -> Row {
        Row {
            id: id.into(),
            name: name.into(),
            source: id.split(':').next().unwrap_or("").into(),
            ..Row::default()
        }
    }

    fn catalog() -> Catalog {
        let mut catalog = Catalog::default();
        catalog.set_extras(extras(
            r#"{"apps":[{"id":"brujula","category":"internet"}]}"#,
            "nodalia",
        ));
        catalog.set_flathub(
            vec![
                component("org.mozilla.firefox", "Firefox", "Web browser"),
                component("org.example.Aardvark", "Aardvark", "A browser too"),
            ],
            PathBuf::from("/icons"),
        );
        let installed = vec![
            Row {
                appstream_id: "org.mozilla.firefox".into(),
                installed: true,
                version: "140".into(),
                ..row(
                    "flatpak:system:app/org.mozilla.firefox/x86_64/stable",
                    "Firefox",
                )
            },
            Row {
                installed: true,
                ..row("pacman:bash", "bash")
            },
        ];
        let updates = vec![
            row(
                "flatpak:system:app/org.mozilla.firefox/x86_64/stable",
                "Firefox",
            ),
            row("pacman:linux", "linux"),
        ];
        catalog.set_state(vec![row("nodalia:brujula", "Brújula")], installed, updates);
        catalog
    }

    #[test]
    fn an_installed_copy_joins_the_flathub_entry_and_keeps_its_scope() {
        let catalog = catalog();
        assert_eq!(catalog.apps().len(), 3, "pacman is not listed as apps");
        let firefox = catalog
            .get("flatpak:system:app/org.mozilla.firefox/x86_64/stable")
            .expect("installed firefox");
        assert!(firefox.installed && firefox.update);
        assert_eq!(firefox.version, "140");
        assert!(catalog
            .get("flatpak:user:app/org.mozilla.firefox/x86_64/stable")
            .is_none());
        assert_eq!(catalog.system_updates(), 1);
        assert_eq!(catalog.app_updates().len(), 1);
    }

    #[test]
    fn search_reads_accents_and_every_word_and_puts_our_apps_first() {
        let catalog = catalog();
        let names = |q: &str| {
            catalog
                .search(q)
                .iter()
                .map(|a| a.name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(names("BRUJULA"), ["Brújula"]);
        assert_eq!(names("web browser"), ["Firefox"]);
        assert_eq!(names("browser"), ["Firefox", "Aardvark"]);
        assert!(names("browser nothing").is_empty());
        assert!(
            names("eb").is_empty(),
            "two letters inside a summary do not count"
        );
        assert!(names("   ").is_empty());
    }

    #[test]
    fn a_category_leads_with_nodalia_and_the_well_known() {
        let catalog = catalog();
        let names: Vec<_> = catalog
            .category(Category::Internet)
            .iter()
            .map(|a| a.name.clone())
            .collect();
        assert_eq!(names, ["Brújula", "Firefox", "Aardvark"]);
    }
}
