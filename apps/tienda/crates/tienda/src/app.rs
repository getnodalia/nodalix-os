//! The window: where to look on the left, the apps on the right, and everything that changes
//! one of them.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use nodalix_nui::dialogs::{sheet, Answer as Reply, Dialog, Dialogs};
use nodalix_nui::theme::Look;
use nodalix_nui::ui::{
    self, pos2, vec2, Key, Modifiers, Rect, Sense, Ui, UiBuilder, ViewportCommand,
};
use nodalix_nui::widgets::{self, MenuLine};
use nodalix_nui::{accel, window, Screen, Shell};
use tienda_core::catalog::{self, Catalog, Row};
use tienda_core::links::{self, Link};
use tienda_core::model::{App, Category, Source};
use tienda_core::permissions::Permission;
use tienda_core::{appstream, popular, webapps};

use crate::cards::{self, Cards};
use crate::detail;
use crate::home;
use crate::i18n::{tr, SECTIONS};
use crate::pictures::Pictures;
use crate::search_provider;
use crate::service::{self, Change, Event, Job, Service, BRUJULA, SYSTEM};

/// Width of the sidebar.
const SIDEBAR: f32 = 230.0;
/// The id of the search field, for the keyboard shortcut.
const SEARCH: &str = "store-search";

const NODALIA_JSON: &str = include_str!("../../../../../nxpm/share/nodalia-apps.json");
const VENDOR_JSON: &str = include_str!("../../../../../nxpm/share/vendor-apps.json");
const RELEASE_JSON: &str = include_str!("../../../../../nxpm/share/release-apps.json");
/// What "add a file" offers to choose.
const IMPORTABLE: &[&str] = &[
    "application/vnd.appimage",
    "application/x-appimage",
    "application/x-iso9660-appimage",
    "application/vnd.debian.binary-package",
    "application/x-deb",
];
const TOOLS_JSON: &str = include_str!("../../../../../nxpm/share/tools.json");
const POPULAR_JSON: &str = include_str!("../../../data/popular.json");
/// How long a page takes to appear.
const ARRIVE: f64 = 0.16;
/// Far more than any app's description of itself.
const METAINFO_LIMIT: u64 = 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Page {
    #[default]
    Discover,
    Nodalia,
    /// The well-known apps, by group.
    Popular,
    Tools,
    /// AppImages, binaries and the official packages of other makers.
    Direct,
    Web,
    Category(Category),
    Installed,
    Updates,
}

/// What the person asked for.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Command {
    Page(Page),
    Show(String),
    /// Puts an app of the suite up front on Discover.
    Feature(String),
    Back,
    Get(String),
    Launch(String),
    Update(String),
    Remove(String),
    UpdateAll,
    UpgradeSystem,
    UpdateBrujula,
    SetUpFlathub,
    CheckUpdates,
    AddWeb,
    /// Asks for an AppImage or a Debian package to add.
    ImportFile,
    Screenshot(String),
    Website(String),
    Shortcuts,
    About,
    Close,
}

#[derive(Clone, Copy)]
enum Menu {
    Refresh,
    AddWeb,
    Shortcuts,
    About,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Flathub {
    Loading,
    Missing,
    SettingUp,
    Ready,
}

/// How a change under way is going.
#[derive(Clone, Debug, PartialEq)]
pub struct Progress {
    pub change: Change,
    /// From 0 to 1; less than 0 when it cannot be told.
    pub fraction: f32,
    pub message: String,
}

#[derive(Clone, Copy)]
enum Ask {
    Remove,
    Tool,
    Import,
    Browser,
    Website,
}

pub struct Store {
    send: Box<dyn Fn(Job)>,
    events: Option<mpsc::Receiver<Event>>,
    pub catalog: Catalog,
    listed: Vec<Row>,
    installed: Vec<Row>,
    updates: Vec<Row>,
    pub page: Page,
    pub query: String,
    /// The app whose page is open: its id, and its AppStream id in case the id changes.
    pub detail: Option<(String, String)>,
    pub flathub: Flathub,
    /// Changes under way, by app id.
    pub busy: HashMap<String, Progress>,
    /// What each Flatpak whose page was opened may reach.
    permissions: HashMap<String, Vec<Permission>>,
    /// The ids flatpak has been asked about.
    asked_permissions: HashSet<String>,
    /// Changes waiting for the one under way: NXPM makes one at a time.
    queue: VecDeque<(String, Change)>,
    pub checking: bool,
    check_failed: bool,
    pub brujula: Option<String>,
    pub browser_present: bool,
    pub trouble: Option<String>,
    pictures: Pictures,
    viewer: Option<String>,
    toast: Option<(String, f64)>,
    dialogs: Dialogs<Ask>,
    /// The app a question is about.
    asked: String,
    data: PathBuf,
    external: crate::launcher::Copies,
    focused: bool,
    /// An AppStream id named on the command line before the catalogue was read.
    wanted: Option<String>,
    loaded: bool,
    /// The app of the suite chosen on Discover.
    chosen: Option<String>,
    /// What is on screen, and since when.
    arrived: (String, f64),
}

impl Store {
    pub fn new(shell: &mut Shell) -> Self {
        let (service, events) = Service::start(shell.ctx.clone());
        let mut this = Self::with(
            Box::new(move |job| service.send(job)),
            glib::user_data_dir(),
        );
        this.events = Some(events);
        this.browser_present = service::has_browser();
        (this.send)(Job::Load);
        this.check_updates();
        this
    }

    /// `send` takes what has to be done outside the window; `data` is the person's data folder.
    pub fn with(send: Box<dyn Fn(Job)>, data: PathBuf) -> Self {
        let mut catalog = Catalog::default();
        let mut extras = catalog::extras(&shipped("nodalia-apps.json", NODALIA_JSON), "nodalia");
        extras.extend(catalog::extras(
            &shipped("vendor-apps.json", VENDOR_JSON),
            "vendor",
        ));
        extras.extend(catalog::extras(
            &shipped("release-apps.json", RELEASE_JSON),
            "release",
        ));
        extras.extend(catalog::extras(&shipped("tools.json", TOOLS_JSON), "tool"));
        catalog.set_extras(extras);
        catalog.set_popular(popular::read(
            &shipped("popular.json", POPULAR_JSON),
            nodalix_base::spanish(),
        ));
        Self {
            send,
            events: None,
            catalog,
            listed: Vec::new(),
            installed: Vec::new(),
            updates: Vec::new(),
            page: Page::default(),
            query: String::new(),
            detail: None,
            flathub: Flathub::Loading,
            busy: HashMap::new(),
            queue: VecDeque::new(),
            checking: false,
            check_failed: false,
            brujula: None,
            browser_present: false,
            trouble: None,
            pictures: Pictures::default(),
            viewer: None,
            toast: None,
            permissions: HashMap::new(),
            asked_permissions: HashSet::new(),
            dialogs: Dialogs::default(),
            asked: String::new(),
            data,
            external: HashMap::new(),
            focused: false,
            wanted: None,
            loaded: false,
            chosen: None,
            arrived: (String::new(), 0.0),
        }
    }

    fn check_updates(&mut self) {
        self.checking = true;
        self.check_failed = false;
        (self.send)(Job::CheckUpdates);
    }

    fn refresh_catalog(&mut self) {
        let mut listed = self.listed.clone();
        let mut updates = self.updates.clone();
        for row in &mut listed {
            if let Some(copy) = self.external.get(&row.id) {
                row.installed = true;
                row.update = false;
                row.version.clone_from(&copy.version);
                row.available_version.clear();
            }
        }
        updates.retain(|row| !self.external.contains_key(&row.id));
        self.catalog
            .set_state(listed, self.installed.clone(), updates);
        if let Some(wanted) = self.wanted.clone() {
            if let Some(app) = self.find(&wanted) {
                self.detail = Some((app.id.clone(), wanted));
                self.wanted = None;
            }
        }
    }

    /// An app by the Store's id or by its AppStream id.
    fn find(&self, id: &str) -> Option<&App> {
        self.catalog.get(id).or_else(|| self.catalog.by_app_id(id))
    }

    /// Opens the page of an app, now or once its catalogue has been read.
    fn show_app(&mut self, id: String) {
        self.query.clear();
        match self.find(&id) {
            Some(app) => self.detail = Some((app.id.clone(), id)),
            None => self.wanted = Some(id),
        }
    }

    /// Leaves the overview's search what it can offer.
    fn write_index(&self) {
        (self.send)(Job::Index(search_provider::index(&self.catalog)));
    }

    /// Asks once what the Flatpak on show may reach.
    fn ask_permissions(&mut self, app: &App) {
        if app.source() == Source::Flatpak && self.asked_permissions.insert(app.id.clone()) {
            (self.send)(Job::Permissions {
                id: app.id.clone(),
                installed: app.installed,
            });
        }
    }

    pub fn current_app(&self) -> Option<&App> {
        let (id, app_id) = self.detail.as_ref()?;
        self.catalog
            .get(id)
            .or_else(|| (!app_id.is_empty()).then(|| self.catalog.by_app_id(app_id))?)
    }

    pub fn has_browser(&self) -> bool {
        self.browser_present
            || self
                .catalog
                .get("nodalia:brujula")
                .is_some_and(|a| a.installed)
    }

    pub fn update_count(&self) -> usize {
        self.catalog.app_updates().len()
            + usize::from(self.catalog.system_updates() > 0)
            + usize::from(self.brujula.is_some())
    }

    /// Whether the change of this app is waiting its turn.
    pub fn queued(&self, id: &str) -> bool {
        self.queue.iter().any(|(other, _)| other == id)
    }

    // ----- changes --------------------------------------------------------------------------

    fn job(id: String, change: Change) -> Job {
        match id.as_str() {
            SYSTEM => Job::UpgradeSystem,
            BRUJULA => Job::UpdateBrujula,
            _ => Job::Change { id, change },
        }
    }

    fn change(&mut self, id: &str, change: Change) {
        if self.external.contains_key(id) || self.busy.contains_key(id) || self.queued(id) {
            return;
        }
        if self.busy.is_empty() {
            self.start(id.to_string(), change);
        } else {
            self.queue.push_back((id.to_string(), change));
        }
    }

    fn start(&mut self, id: String, change: Change) {
        self.busy.insert(
            id.clone(),
            Progress {
                change: change.clone(),
                fraction: -1.0,
                message: String::new(),
            },
        );
        (self.send)(Self::job(id, change));
    }

    fn name_of(&self, id: &str) -> String {
        match id {
            SYSTEM => tr("System").to_string(),
            BRUJULA => "Brújula".to_string(),
            _ if [service::IMPORT, service::REF, service::BUNDLE]
                .iter()
                .any(|prefix| id.starts_with(prefix)) =>
            {
                let name = id.rsplit('/').next().unwrap_or(id);
                name.strip_suffix(".flatpakref").unwrap_or(name).to_string()
            }
            _ => self
                .catalog
                .get(id)
                .map_or_else(|| id.to_string(), |a| a.name.clone()),
        }
    }

    fn finished(&mut self, ctx: &ui::Context, id: String, error: Option<String>) {
        let name = self.name_of(&id);
        let done = self.busy.remove(&id);
        // What is installed has what it was given, not what the catalogue says it would ask.
        self.permissions.remove(&id);
        self.asked_permissions.remove(&id);
        if let Some((next, change)) = self.queue.pop_front() {
            self.start(next, change);
        }
        if let Some(error) = error {
            self.dialogs.notice(
                tr("Couldn't finish: {name}").replace("{name}", &name),
                error,
            );
            return;
        }
        let Some(done) = done else {
            return;
        };
        let text = match (id.as_str(), done.change) {
            (SYSTEM, _) => {
                self.updates.retain(|r| r.source != "pacman");
                tr("The system is up to date").to_string()
            }
            (BRUJULA, _) => {
                self.brujula = None;
                tr("{name} is up to date").replace("{name}", &name)
            }
            (_, change) => {
                self.updates.retain(|r| r.id != id);
                match change {
                    Change::Install => tr("{name} is installed"),
                    Change::Remove => tr("{name} was removed"),
                    Change::Update => tr("{name} is up to date"),
                }
                .replace("{name}", &name)
            }
        };
        self.refresh_catalog();
        self.toast = Some((text, ctx.input(|i| i.time)));
    }

    pub fn handle(&mut self, ctx: &ui::Context, event: Event) {
        match event {
            Event::Flathub(components, icons) => {
                self.catalog.set_flathub(components, icons);
                self.flathub = Flathub::Ready;
                self.refresh_catalog();
                self.write_index();
            }
            Event::NoFlathub => self.flathub = Flathub::Missing,
            Event::External(copies) => {
                if self.external != copies {
                    self.queue.retain(|(id, _)| !copies.contains_key(id));
                    self.external = copies;
                    if self.loaded {
                        self.refresh_catalog();
                        self.write_index();
                    }
                }
            }
            Event::State { listed, installed } => {
                for row in listed.iter().filter(|r| r.installed) {
                    self.external.remove(&row.id);
                }
                self.listed = listed;
                self.installed = installed;
                self.loaded = true;
                self.refresh_catalog();
                self.write_index();
            }
            Event::CheckFailed => {
                self.checking = false;
                self.check_failed = true;
            }
            Event::Updates(rows) => {
                self.updates = rows;
                self.checking = false;
                self.refresh_catalog();
            }
            Event::Brujula(version) => self.brujula = version,
            Event::Web(mut web) => {
                for app in &mut web {
                    if let Some(offer) = webapps::OFFERS.iter().find(|o| o.url == app.app_id) {
                        app.summary = tr(offer.summary).to_string();
                    }
                }
                self.catalog.set_web(web);
            }
            Event::Progress {
                id,
                progress,
                message,
            } => {
                if let Some(busy) = self.busy.get_mut(&id) {
                    busy.fraction = progress;
                    busy.message = message;
                }
            }
            Event::Finished { id, error } => self.finished(ctx, id, error),
            Event::Picture(address, picture) => self.pictures.arrived(ctx, address, picture),
            Event::Permissions(id, found) => {
                if let Some(found) = found {
                    self.permissions.insert(id, found);
                }
            }
            Event::Trouble(error) => self.trouble = Some(error),
        }
    }

    // ----- commands -------------------------------------------------------------------------

    fn get(&mut self, id: &str) {
        let Some(app) = self.catalog.get(id).cloned() else {
            return;
        };
        if app.source() == Source::Tool {
            // The whole system moves with it: said before the password is asked.
            self.asked = id.to_string();
            self.dialogs.present(Dialog::Confirm {
                heading: tr("Install {name}?").replace("{name}", &app.name),
                body: tr("The system is updated at the same time, which is the safe way to add programs to it. You will be asked for your password.").into(),
                accept: tr("Install").into(),
                ask: Ask::Tool,
            });
            return;
        }
        if app.source() != Source::Web {
            self.change(id, Change::Install);
            return;
        }
        if !self.has_browser() {
            self.dialogs.present(Dialog::Confirm {
                heading: tr("Web apps need Brújula").into(),
                body: tr(
                    "Brújula is Nodalia's browser and opens web apps in windows of their own.",
                )
                .into(),
                accept: tr("Install Brújula").into(),
                ask: Ask::Browser,
            });
            return;
        }
        (self.send)(Job::AddWeb {
            key: app.id.clone(),
            name: app.name.clone(),
            url: app.app_id.clone(),
        });
    }

    /// The command that opens an installed app.
    pub fn launcher(&self, app: &App) -> Option<Vec<String>> {
        if let Some(copy) = self.external.get(&app.id) {
            return Some(vec![copy.program.clone()]);
        }
        let applications = self.data.join("applications");
        let entry = |file: String| {
            vec![
                "gio".to_string(),
                "launch".to_string(),
                applications.join(file).to_string_lossy().into_owned(),
            ]
        };
        if !app.command.is_empty() {
            return None;
        }
        let (_, rest) = app.id.split_once(':')?;
        match app.source() {
            Source::Flatpak => {
                let reference = rest.split_once(':').map_or(rest, |(_, r)| r);
                let name = reference.split('/').nth(1)?;
                Some(vec!["flatpak".into(), "run".into(), name.into()])
            }
            Source::Web => Some(entry(format!("brujula-webapp-{rest}.desktop"))),
            Source::Vendor => Some(entry(format!("os.nodalix.nxpm.vendor-{rest}.desktop"))),
            Source::Release => Some(entry(format!("os.nodalix.nxpm.release-{rest}.desktop"))),
            Source::Nodalia | Source::AppImage => {
                let file = format!("os.nodalix.nxpm.{rest}.desktop");
                // The system's own Brújula has no entry of NXPM's.
                if rest == "brujula" && !applications.join(&file).is_file() {
                    Some(vec!["brujula".into()])
                } else {
                    Some(entry(file))
                }
            }
            Source::System | Source::Tool => None,
        }
    }

    pub fn run(&mut self, ctx: &ui::Context, command: Command) {
        match command {
            Command::Page(page) => {
                self.page = page;
                self.detail = None;
                self.query.clear();
            }
            Command::Show(id) => {
                let app_id = self
                    .catalog
                    .get(&id)
                    .map(|a| a.app_id.clone())
                    .unwrap_or_default();
                self.detail = Some((id, app_id));
            }
            Command::Feature(id) => self.chosen = Some(id),
            Command::Back => self.detail = None,
            Command::Get(id) => self.get(&id),
            Command::Launch(id) => {
                if let Some(arguments) = self.catalog.get(&id).and_then(|a| self.launcher(a)) {
                    (self.send)(Job::Open(arguments));
                }
            }
            Command::Update(id) => self.change(&id, Change::Update),
            Command::Remove(id) if self.external.contains_key(&id) => {}
            Command::Remove(id) => {
                let Some(app) = self.catalog.get(&id) else {
                    return;
                };
                let body = if app.source() == Source::Tool {
                    tr("It is removed from the system, unless something else still needs it. You will be asked for your password.")
                } else if app.source() == Source::Web {
                    tr("Its data kept by the browser, such as the session you signed in with, is removed too.")
                } else {
                    tr("The app is removed. Your documents are kept.")
                };
                let heading = tr("Remove {name}?").replace("{name}", &app.name);
                self.asked = id;
                self.dialogs.present(Dialog::Confirm {
                    heading,
                    body: body.into(),
                    accept: tr("Remove").into(),
                    ask: Ask::Remove,
                });
            }
            Command::UpdateAll => {
                let ids: Vec<String> = self
                    .catalog
                    .app_updates()
                    .iter()
                    .map(|a| a.id.clone())
                    .collect();
                for id in ids {
                    self.change(&id, Change::Update);
                }
                if self.brujula.is_some() {
                    self.change(BRUJULA, Change::Update);
                }
            }
            Command::UpgradeSystem => self.change(SYSTEM, Change::Update),
            Command::UpdateBrujula => self.change(BRUJULA, Change::Update),
            Command::SetUpFlathub => {
                self.flathub = Flathub::SettingUp;
                (self.send)(Job::SetUpFlathub);
            }
            Command::CheckUpdates => {
                if !self.checking {
                    self.check_updates();
                    (self.send)(Job::Load);
                }
            }
            Command::AddWeb => self.dialogs.present(Dialog::Text {
                heading: tr("Address of the website").into(),
                text: String::new(),
                accept: tr("Add").into(),
                ask: Ask::Website,
            }),
            // The window asks the desktop for the file; see `draw`.
            Command::ImportFile => {}
            Command::Screenshot(address) => self.viewer = Some(address),
            Command::Website(address) => {
                // It comes from a catalogue: only a web page is opened.
                if address.starts_with("https://") || address.starts_with("http://") {
                    (self.send)(Job::Open(vec!["xdg-open".into(), address]));
                }
            }
            Command::Shortcuts => self.dialogs.present(Dialog::Shortcuts(SECTIONS)),
            Command::About => self.dialogs.present(Dialog::About {
                name: tr("Store").into(),
                comments: tr("Apps of every kind, installed and kept up to date from one place.")
                    .into(),
                version: env!("CARGO_PKG_VERSION"),
                icon: "package",
            }),
            Command::Close => ctx.send_viewport_cmd(ViewportCommand::Close),
        }
    }

    fn answer(&mut self, answer: Reply<Ask>) {
        match answer {
            Reply::Yes(Ask::Remove) => {
                let id = std::mem::take(&mut self.asked);
                if let Some(web) = id.strip_prefix("web:") {
                    (self.send)(Job::RemoveWeb(web.to_string()));
                } else {
                    self.change(&id, Change::Remove);
                }
            }
            Reply::Yes(Ask::Tool) => {
                let id = std::mem::take(&mut self.asked);
                self.change(&id, Change::Install);
            }
            Reply::Yes(Ask::Import) => {
                let id = std::mem::take(&mut self.asked);
                self.change(&id, Change::Install);
                self.page = Page::Installed;
                self.detail = None;
            }
            Reply::Yes(Ask::Browser) => self.change("nodalia:brujula", Change::Install),
            Reply::Text(Ask::Website, typed) => match webapps::address(&typed) {
                Some(url) => {
                    if self.has_browser() {
                        (self.send)(Job::AddWeb {
                            key: "web:custom".into(),
                            name: String::new(),
                            url,
                        });
                        self.page = Page::Installed;
                    } else {
                        self.dialogs.present(Dialog::Confirm {
                            heading: tr("Web apps need Brújula").into(),
                            body: tr(
                                "Brújula is Nodalia's browser and opens web apps in windows of their own.",
                            )
                            .into(),
                            accept: tr("Install Brújula").into(),
                            ask: Ask::Browser,
                        });
                    }
                }
                None => self.dialogs.notice(
                    tr("Add a website as an app"),
                    tr("That is not a web address."),
                ),
            },
            _ => {}
        }
    }

    /// Asks before an app a web page offers is installed, saying who is really asked for it.
    fn ask_remote_ref(&mut self, address: &str) {
        let Some(host) = links::host(address) else {
            return;
        };
        let name = address.rsplit('/').next().unwrap_or(address);
        let name = name.strip_suffix(".flatpakref").unwrap_or(name).to_string();
        let body = tr("It is downloaded from {host} and added only for your account. Only install from sites you trust.")
            .replace("{host}", host);
        self.ask_flatpak(format!("{}{address}", service::REF), &name, body);
    }

    /// Asks before a `.flatpakref` file is installed, saying where the app really comes from.
    fn ask_ref_file(&mut self, path: &Path) {
        let found = read_small(path, links::REF_LIMIT).and_then(|text| links::flatpak_ref(&text));
        let Some(found) = found else {
            self.cannot_open(path);
            return;
        };
        let name = if found.title.is_empty() {
            &found.name
        } else {
            &found.title
        };
        let from = links::host(&found.url).unwrap_or(&found.url);
        let body = tr("It is downloaded from {host} and added only for your account. Only install from sites you trust.")
            .replace("{host}", from);
        let name = name.clone();
        self.ask_flatpak(format!("{}{}", service::REF, path.display()), &name, body);
    }

    fn ask_bundle(&mut self, path: &Path) {
        let name = path
            .file_stem()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let body = tr("Nobody has checked a file like this one. It is added only for your account; only install it if you trust where it came from.");
        self.ask_flatpak(
            format!("{}{}", service::BUNDLE, path.display()),
            &name,
            body.into(),
        );
    }

    fn ask_flatpak(&mut self, id: String, name: &str, body: String) {
        self.asked = id;
        self.dialogs.present(Dialog::Confirm {
            heading: tr("Install {name}?").replace("{name}", name),
            body,
            accept: tr("Install").into(),
            ask: Ask::Import,
        });
    }

    /// Shows the app a description file is about.
    fn show_metainfo(&mut self, path: &Path) {
        let id = read_small(path, METAINFO_LIMIT)
            .map(|text| appstream::parse(text.as_bytes(), ""))
            .and_then(|found| found.into_iter().next())
            .map(|component| component.id);
        match id {
            Some(id) if !id.is_empty() => {
                self.show_app(id.trim_end_matches(".desktop").to_string());
            }
            _ => self.cannot_open(path),
        }
    }

    fn cannot_open(&mut self, path: &Path) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.dialogs.notice(
            tr("Couldn't open {name}").replace("{name}", &name),
            tr("The file is not what its name says, or it cannot be read."),
        );
    }

    /// Asks before a file of the person's is added to their apps.
    pub fn ask_import(&mut self, path: &std::path::Path) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let text = path.to_string_lossy();
        let body = match service::import_kind(&text) {
            Some("appimage") => tr("It is copied to your Applications folder and gets a place in the menu with its own icon. Only add files from someone you trust."),
            Some(_) => tr("It is unpacked into your Applications folder without running its scripts, and nothing is installed into the system. Only add files from someone you trust."),
            None => {
                self.dialogs.notice(
                    tr("Add a file you downloaded"),
                    tr("Only AppImage files and Debian packages can be added."),
                );
                return;
            }
        };
        self.asked = format!("{}{text}", service::IMPORT);
        self.dialogs.present(Dialog::Confirm {
            heading: tr("Add {name} to your apps?").replace("{name}", &name),
            body: body.into(),
            accept: tr("Add").into(),
            ask: Ask::Import,
        });
    }

    // ----- showing --------------------------------------------------------------------------

    fn title_of_page(&self) -> &'static str {
        match self.page {
            Page::Discover => tr("Discover"),
            Page::Nodalia => tr("Nodalia"),
            Page::Popular => tr("Popular"),
            Page::Tools => tr("Terminal"),
            Page::Direct => tr("AppImage and binaries"),
            Page::Web => tr("Web apps"),
            Page::Category(category) => category_name(category),
            Page::Installed => tr("Installed"),
            Page::Updates => tr("Updates"),
        }
    }

    fn sidebar(&mut self, ui: &mut Ui, look: &Look, area: Rect, commands: &mut Vec<Command>) {
        let inner = window::sidebar(ui, look, area);
        let mut side = ui.new_child(UiBuilder::new().id_salt("sidebar").max_rect(inner));
        side.spacing_mut().item_spacing.y = 2.0;
        let id = ui::Id::unique(SEARCH);
        let field = widgets::search_field(
            &mut side,
            look,
            id,
            &mut self.query,
            tr("Search"),
            tr("Search apps"),
        );
        if field.changed() {
            self.detail = None;
        }
        side.add_space(6.0);
        ui::ScrollArea::vertical()
            .id_salt("sidebar-rows")
            .auto_shrink(false)
            .show(&mut side, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let mut entry = |ui: &mut Ui, icon: &str, page: Page, label: &str, note: &str| {
                    let chosen = self.page == page && self.query.is_empty();
                    if widgets::row(ui, look, icon, label, note, chosen).clicked() {
                        commands.push(Command::Page(page));
                    }
                };
                entry(ui, "sparkle", Page::Discover, tr("Discover"), "");
                entry(ui, "star", Page::Nodalia, tr("Nodalia"), "");
                entry(ui, "grid", Page::Popular, tr("Popular"), "");
                entry(ui, "terminal", Page::Tools, tr("Terminal"), "");
                entry(ui, "package", Page::Direct, tr("AppImage and binaries"), "");
                entry(ui, "globe", Page::Web, tr("Web apps"), "");
                ui.add_space(10.0);
                ui.label(
                    ui::RichText::new(tr("Categories"))
                        .font(look.medium(11.5))
                        .color(look.faint()),
                );
                for category in Category::ALL {
                    entry(
                        ui,
                        category_icon(category),
                        Page::Category(category),
                        category_name(category),
                        "",
                    );
                }
                ui.add_space(10.0);
                entry(ui, "check-square", Page::Installed, tr("Installed"), "");
                let count = self.update_count();
                let note = if count > 0 {
                    count.to_string()
                } else {
                    String::new()
                };
                entry(ui, "refresh", Page::Updates, tr("Updates"), &note);
            });
    }

    fn content(&mut self, ui: &mut Ui, look: &Look, area: Rect, commands: &mut Vec<Command>) {
        window::island(ui, look, area);
        let mut inner = area.shrink2(vec2(18.0, 14.0));
        if let Some(trouble) = self.trouble.clone() {
            let bar = Rect::from_min_size(inner.min, vec2(inner.width(), 34.0));
            if cards::trouble(ui, look, bar, &trouble) {
                self.trouble = None;
            }
            inner.min.y = bar.bottom() + 10.0;
        }
        let mut child = ui.new_child(UiBuilder::new().id_salt("content").max_rect(inner));
        let ui = &mut child;
        self.arrive(ui, look);
        let app = self.current_app().cloned();
        if let Some(app) = &app {
            self.ask_permissions(app);
        }
        let mut cards = Cards {
            look,
            pictures: &mut self.pictures,
            busy: &self.busy,
            queued: self.queue.iter().map(|(id, _)| id.clone()).collect(),
            commands,
            chips: false,
            external: &self.external,
        };
        if let Some(app) = app {
            let ask = |address: String| (self.send)(Job::Picture(address));
            let permissions = self.permissions.get(&app.id).map(Vec::as_slice);
            detail::show(ui, &mut cards, &app, permissions, ask);
        } else if !self.query.trim().is_empty() {
            let found = self.catalog.search(&self.query);
            cards.list(
                ui,
                ("search", self.query.as_str()),
                &found,
                tr("Nothing found."),
            );
        } else {
            match self.page {
                Page::Discover => home::discover(
                    ui,
                    &mut cards,
                    &self.catalog,
                    self.flathub,
                    self.loaded,
                    self.chosen.as_deref(),
                ),
                Page::Popular => home::popular(ui, &mut cards, &self.catalog, self.loaded),
                Page::Tools => home::tools(ui, &mut cards, &self.catalog, self.loaded),
                Page::Nodalia => {
                    let found = self.catalog.of_source(Source::Nodalia);
                    cards.list(ui, "nodalia", &found, tr("Reading the catalogue…"));
                }
                Page::Direct => home::direct(ui, &mut cards, &self.catalog, self.loaded),
                Page::Web => {
                    if cards::link(ui, look, tr("Add a website as an app")) {
                        cards.commands.push(Command::AddWeb);
                    }
                    ui.add_space(8.0);
                    let found = self.catalog.of_source(Source::Web);
                    cards.list(ui, "web", &found, tr("Nothing here yet."));
                }
                Page::Category(category) => {
                    let found = self.catalog.category(category);
                    if self.flathub == Flathub::Missing || self.flathub == Flathub::SettingUp {
                        cards.flathub_banner(ui, self.flathub);
                        ui.add_space(10.0);
                    }
                    cards.list(ui, category_icon(category), &found, tr("Nothing here yet."));
                }
                Page::Installed => {
                    let found = self.catalog.installed_apps();
                    cards.list(ui, "installed", &found, tr("Nothing here yet."));
                }
                Page::Updates => updates(
                    ui,
                    &mut cards,
                    &self.catalog,
                    self.checking,
                    self.check_failed,
                    self.brujula.as_deref(),
                ),
            }
        }
    }

    /// A page fades in when it takes the place of another.
    fn arrive(&mut self, ui: &mut Ui, look: &Look) {
        let now = ui.input(|i| i.time);
        let shown = match &self.detail {
            Some((id, _)) => id.clone(),
            None => format!("{:?} {}", self.page, !self.query.trim().is_empty()),
        };
        if self.arrived.0 != shown {
            // The first page is just there.
            let since = if self.arrived.0.is_empty() {
                now - ARRIVE
            } else {
                now
            };
            self.arrived = (shown, since);
        }
        let done = ((now - self.arrived.1) / ARRIVE).clamp(0.0, 1.0) as f32;
        if done < 1.0 && !look.system.reduced_motion {
            ui.multiply_opacity(done);
            ui.ctx().request_repaint();
        }
    }

    fn viewer(&mut self, ctx: &ui::Context, look: &Look) {
        let Some(address) = self.viewer.clone() else {
            return;
        };
        let room = ctx.content_rect().size() - vec2(120.0, 140.0);
        let send = &self.send;
        let texture = self
            .pictures
            .remote(&address, |a| send(Job::Picture(a)))
            .map(|t| (t.id(), t.size_vec2()));
        let mut clicked = false;
        let left = sheet(
            ctx,
            look,
            ui::Id::unique(("screenshot", address.as_str())),
            room.x + 40.0,
            |ui| {
                let size = texture.map_or(vec2(room.x, room.y * 0.6), |(_, size)| {
                    size * (room.x / size.x).min(room.y / size.y).min(1.0)
                });
                ui.vertical_centered(|ui| {
                    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                    response.widget_info(|| {
                        ui::WidgetInfo::labeled(ui::Role::Image, true, tr("Screenshot"))
                    });
                    cards::picture(ui, look, rect, texture.map(|(id, _)| id));
                    clicked = response.clicked();
                });
            },
        );
        if left || clicked {
            self.viewer = None;
            ctx.request_repaint();
        }
    }

    fn keys(&mut self, ctx: &ui::Context, commands: &mut Vec<Command>) {
        if self.dialogs.is_open() || self.viewer.is_some() {
            return;
        }
        ctx.input_mut(|i| {
            if i.consume_key(Modifiers::COMMAND, Key::F) {
                ctx.memory_mut(|m| m.request_focus(ui::Id::unique(SEARCH)));
            }
            if i.consume_key(Modifiers::COMMAND, Key::R) {
                commands.push(Command::CheckUpdates);
            }
            if i.consume_key(Modifiers::COMMAND, Key::W) {
                commands.push(Command::Close);
            }
            if i.consume_key(Modifiers::ALT, Key::ArrowLeft) {
                commands.push(Command::Back);
            }
            if i.consume_key(Modifiers::NONE, Key::Escape) {
                if self.detail.is_some() {
                    commands.push(Command::Back);
                } else {
                    self.query.clear();
                }
            }
        });
    }

    fn draw(&mut self, ui: &mut Ui, shell: &mut Shell) {
        let ctx = ui.ctx().clone();
        let look = &shell.look;
        let (header, content) = window::frame(ui, look);
        let mut commands = Vec::new();
        self.keys(&ctx, &mut commands);
        let spanish = nodalix_base::spanish();
        let line = |icon, label, keys: &str, action| MenuLine {
            icon,
            label,
            shortcut: accel::label(keys, spanish),
            action,
        };
        let menu = vec![
            vec![
                line(
                    "refresh",
                    tr("Look for updates"),
                    "<Control>r",
                    Menu::Refresh,
                ),
                line("plus", tr("Add a website as an app"), "", Menu::AddWeb),
            ],
            vec![
                line("keyboard", tr("Keyboard shortcuts"), "", Menu::Shortcuts),
                line("info", tr("About"), "", Menu::About),
            ],
        ];
        let subtitle = match self.current_app() {
            Some(app) => app.name.clone(),
            None if !self.query.trim().is_empty() => tr("Search").to_string(),
            None => self.title_of_page().to_string(),
        };
        let detail = self.detail.is_some();
        let (mut back, mut chosen) = (false, None);
        window::header(
            ui,
            look,
            header,
            tr("Store"),
            &subtitle,
            |ui| {
                if detail {
                    back = widgets::icon_button(ui, look, "chevron-left", tr("Back")).clicked();
                }
            },
            |ui| {
                chosen = widgets::menu_button(ui, look, "more-horizontal", tr("Menu"), &menu);
            },
        );
        if back {
            commands.push(Command::Back);
        }
        if let Some(chosen) = chosen {
            commands.push(match chosen {
                Menu::Refresh => Command::CheckUpdates,
                Menu::AddWeb => Command::AddWeb,
                Menu::Shortcuts => Command::Shortcuts,
                Menu::About => Command::About,
            });
        }
        let side = Rect::from_min_size(content.min, vec2(SIDEBAR - window::GAP, content.height()));
        self.sidebar(ui, look, side, &mut commands);
        let main = Rect::from_min_max(pos2(side.right() + window::GAP, content.top()), content.max);
        self.content(ui, look, main, &mut commands);
        for command in commands {
            if command == Command::ImportFile {
                shell
                    .desktop
                    .choose_files(tr("Add a file you downloaded"), tr("Apps"), IMPORTABLE);
            }
            self.run(&ctx, command);
            ctx.request_repaint();
        }
        for address in self.pictures.take_wanted() {
            (self.send)(Job::Picture(address));
        }
        self.viewer(&ctx, look);
        if let Some(answer) = self.dialogs.show(&ctx, look, tr) {
            self.answer(answer);
        }
        if let Some((text, since)) = &self.toast {
            widgets::toast(&ctx, look, text, *since);
        }
        window::edges(ui);
    }
}

impl Screen for Store {
    fn ui(&mut self, ui: &mut Ui, shell: &mut Shell) {
        let waiting: Vec<Event> = self
            .events
            .as_ref()
            .map(|e| e.try_iter().collect())
            .unwrap_or_default();
        for event in waiting {
            self.handle(&ui.ctx().clone(), event);
        }
        let focused = ui.input(|input| input.focused);
        if focused && !self.focused && self.loaded {
            let ids = self
                .listed
                .iter()
                .filter(|row| row.source == "nodalia" && !row.installed)
                .map(|row| row.id.clone())
                .collect();
            (self.send)(Job::Scan(ids));
        }
        self.focused = focused;
        self.draw(ui, shell);
    }

    fn open(&mut self, arguments: &[String], _shell: &mut Shell) {
        for argument in arguments {
            match links::parse(argument) {
                Some(Link::App(id) | Link::Store(id)) => self.show_app(id),
                Some(Link::Search(words)) => {
                    self.detail = None;
                    self.query = words;
                }
                Some(Link::RemoteRef(address)) => self.ask_remote_ref(&address),
                Some(Link::RefFile(path)) => self.ask_ref_file(&path),
                Some(Link::Bundle(path)) => self.ask_bundle(&path),
                Some(Link::Metainfo(path)) => self.show_metainfo(&path),
                Some(Link::Import(path)) => self.ask_import(&path),
                None => {}
            }
        }
    }

    fn reply(&mut self, reply: nodalix_nui::Reply, _shell: &mut Shell) {
        if let nodalix_nui::Reply::Files(files) = reply {
            if let Some(path) = files.first() {
                self.ask_import(path);
            }
        }
    }

    fn title(&self) -> String {
        tr("Store").to_string()
    }
}

/// A file of text no bigger than `limit`; anything else is not what it claims to be.
fn read_small(path: &Path, limit: u64) -> Option<String> {
    use std::io::Read;
    let file = std::fs::File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut text = String::new();
    file.take(limit + 1).read_to_string(&mut text).ok()?;
    (text.len() as u64 <= limit).then_some(text)
}

/// The catalogue installed with the system, or the one built into the app.
fn shipped(file: &str, built_in: &str) -> String {
    std::fs::read_to_string(PathBuf::from("/usr/share/nodalix").join(file))
        .unwrap_or_else(|_| built_in.to_string())
}

pub fn category_name(category: Category) -> &'static str {
    match category {
        Category::Internet => tr("Internet"),
        Category::Office => tr("Office"),
        Category::Graphics => tr("Graphics"),
        Category::AudioVideo => tr("Music and video"),
        Category::Development => tr("Development"),
        Category::Games => tr("Games"),
        Category::Science => tr("Science and learning"),
        Category::Utility => tr("Utilities"),
    }
}

fn category_icon(category: Category) -> &'static str {
    match category {
        Category::Internet => "globe",
        Category::Office => "file-text",
        Category::Graphics => "palette",
        Category::AudioVideo => "music",
        Category::Development => "code",
        Category::Games => "play",
        Category::Science => "bulb",
        Category::Utility => "settings",
    }
}

fn updates(
    ui: &mut Ui,
    cards: &mut Cards,
    catalog: &Catalog,
    checking: bool,
    failed: bool,
    brujula: Option<&str>,
) {
    let apps = catalog.app_updates();
    let system = catalog.system_updates();
    let look = cards.look;
    ui.horizontal(|ui| {
        let summary = if checking {
            tr("Looking for updates…").to_string()
        } else if apps.is_empty() {
            String::new()
        } else {
            tr("{count} apps have an update").replace("{count}", &apps.len().to_string())
        };
        ui.label(ui::RichText::new(summary).color(look.quiet()));
        ui.with_layout(ui::Layout::right_to_left(ui::Align::Center), |ui| {
            let shared = look.shared();
            let many = apps.len() + usize::from(brujula.is_some()) > 1;
            if many
                && nodalix_nui::ndl::creator::primary_button(ui, &shared, tr("Update all"), true)
                    .clicked()
            {
                cards.commands.push(Command::UpdateAll);
            }
            if nodalix_nui::ndl::creator::secondary_button(
                ui,
                &shared,
                tr("Look for updates"),
                !checking,
            )
            .clicked()
            {
                cards.commands.push(Command::CheckUpdates);
            }
        });
    });
    ui.add_space(10.0);
    if system == 0 && brujula.is_none() && apps.is_empty() {
        if !checking {
            let rect = ui.available_rect_before_wrap();
            let (icon, text) = if failed {
                ("warning", tr("Couldn't look for updates."))
            } else {
                ("check", tr("Everything is up to date"))
            };
            widgets::empty(ui, look, rect, icon, text);
        }
        return;
    }
    ui::ScrollArea::vertical()
        .id_salt("updates")
        .auto_shrink(false)
        .show(ui, |ui| {
            cards::clear_of_the_bar(ui);
            if system > 0 {
                let title = tr("{count} official packages").replace("{count}", &system.to_string());
                if cards.notice(
                    ui,
                    SYSTEM,
                    &title,
                    tr("Official packages are updated all together, so the system stays consistent."),
                    tr("Update system"),
                ) {
                    cards.commands.push(Command::UpgradeSystem);
                }
                ui.add_space(10.0);
            }
            if let Some(version) = brujula {
                let title = tr("Brújula {version} is ready").replace("{version}", version);
                if cards.notice(
                    ui,
                    BRUJULA,
                    &title,
                    tr("Updated on its own, apart from the system."),
                    tr("Update"),
                ) {
                    cards.commands.push(Command::UpdateBrujula);
                }
                ui.add_space(10.0);
            }
            cards.grid(ui, &apps);
        });
}
