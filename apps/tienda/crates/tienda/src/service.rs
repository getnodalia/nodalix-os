//! Everything that takes time, on a thread of its own: NXPM, flatpak, Flathub's catalogue,
//! pictures from the network and Brújula's web apps.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use glib::variant::ToVariant;
use nodalix_nui::ui;
use nodalix_nui::worker::{teller, Teller, Worker};
use nodalix_online::{Client, Rules};
use tienda_core::appstream::{self, Component};
use tienda_core::catalog::Row;
use tienda_core::permissions::{self, Permission};
use tienda_core::{flathub, webapps};

use crate::i18n::tr;
use crate::nxpm::Nxpm;

/// Screenshots rarely change.
const PICTURES: Rules = Rules {
    fresh: Duration::from_secs(7 * 24 * 3600),
    gap: Duration::from_millis(20),
};
/// Brújula's independent updater, part of the system.
const INDEPENDENT: &str = "/usr/lib/nodalix-updater/independent_apps.py";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Install,
    Remove,
    Update,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Job {
    /// Everything that is read without the network: catalogues, what is installed, web apps.
    Load,
    Scan(Vec<String>),
    CheckUpdates,
    Change {
        id: String,
        change: Change,
    },
    UpgradeSystem,
    UpdateBrujula,
    SetUpFlathub,
    /// Runs a command that opens something, detached.
    Open(Vec<String>),
    AddWeb {
        key: String,
        name: String,
        url: String,
    },
    RemoveWeb(String),
    Picture(String),
    /// What the Flatpak of this id may reach.
    Permissions {
        id: String,
        installed: bool,
    },
    /// Leaves the overview's search what it can offer.
    Index(String),
}

/// A picture ready to be drawn.
pub struct Rgba {
    pub size: [usize; 2],
    pub pixels: Vec<u8>,
}

pub enum Event {
    External(crate::launcher::Copies),
    Flathub(Vec<Component>, PathBuf),
    NoFlathub,
    State {
        listed: Vec<Row>,
        installed: Vec<Row>,
    },
    Updates(Vec<Row>),
    /// The check itself failed: nothing is known.
    CheckFailed,
    /// Independent system apps with a newer version: package and version.
    Brujula(Option<String>),
    Web(Vec<tienda_core::model::App>),
    /// A change under way: how far, what it is doing.
    Progress {
        id: String,
        progress: f32,
        message: String,
    },
    Finished {
        id: String,
        error: Option<String>,
    },
    Picture(String, Option<Rgba>),
    /// `None` when flatpak could not say.
    Permissions(String, Option<Vec<Permission>>),
    Trouble(String),
}

/// The id the system upgrade goes by.
pub const SYSTEM: &str = "system";
pub const BRUJULA: &str = "brujula-native";
/// Before the path of a file being added: its change is queued like any other.
pub const IMPORT: &str = "import:";
/// Before the file or address of a `.flatpakref`.
pub const REF: &str = "ref:";
/// Before the path of a `.flatpak` bundle.
pub const BUNDLE: &str = "bundle:";

struct State {
    teller: Teller<Event>,
    nxpm: Option<Nxpm>,
    client: Client,
    data: PathBuf,
}

pub struct Service {
    worker: Worker<State>,
}

impl Service {
    pub fn start(window: ui::Context) -> (Self, mpsc::Receiver<Event>) {
        let (teller, events) = teller(window);
        let worker = Worker::start(move |_| State {
            nxpm: Nxpm::connect()
                .map_err(|e| teller.tell(Event::Trouble(e)))
                .ok(),
            teller,
            client: Client::new("Store"),
            data: glib::user_data_dir(),
        });
        (Self { worker }, events)
    }

    pub fn send(&self, job: Job) {
        self.worker.send(move |state| {
            glib::spawn_future_local(run(state.clone(), job));
        });
    }
}

fn language() -> &'static str {
    if nodalix_base::spanish() {
        "es"
    } else {
        ""
    }
}

async fn run(state: Rc<State>, job: Job) {
    let teller = state.teller.clone();
    match job {
        Job::Load => {
            teller.tell(Event::Web(webapps::apps(&state.data)));
            load_state(&state).await;
            load_flathub(&state).await;
            // Which of the suite has nothing to download yet. It asks GitHub, so it comes last;
            // NXPM remembers the answer and the next listing says it, also when the check
            // itself failed half way.
            if let Some(nxpm) = &state.nxpm {
                let _ = nxpm.check_catalog("nodalia").await;
                load_state(&state).await;
            }
        }
        Job::Scan(ids) => {
            teller.tell(Event::External(crate::launcher::discover(
                &state.data,
                ids.iter().map(String::as_str),
            )));
        }
        Job::CheckUpdates => {
            check_brujula(&teller).await;
            let checked = match &state.nxpm {
                Some(nxpm) => nxpm.updates().await,
                None => Err("NXPM".to_string()),
            };
            match checked {
                Ok(rows) => teller.tell(Event::Updates(rows)),
                Err(error) => {
                    teller.tell(Event::CheckFailed);
                    teller.tell(Event::Trouble(error));
                }
            }
        }
        Job::Change { id, change } => {
            let error = change_app(&state, &id, change).await.err();
            teller.tell(Event::Finished { id, error });
            load_state(&state).await;
        }
        Job::UpgradeSystem => {
            let error = match &state.nxpm {
                Some(nxpm) => follow(&teller, nxpm, SYSTEM, "UpgradeSystem", None)
                    .await
                    .err(),
                None => Some("NXPM".to_string()),
            };
            teller.tell(Event::Finished {
                id: SYSTEM.to_string(),
                error,
            });
            load_state(&state).await;
        }
        Job::UpdateBrujula => {
            let error = command(&["systemctl", "start", "nodalix-update-independent.service"])
                .await
                .err();
            teller.tell(Event::Finished {
                id: BRUJULA.to_string(),
                error,
            });
            check_brujula(&teller).await;
        }
        Job::SetUpFlathub => {
            for step in flathub::setup() {
                if let Err(error) = command(&step).await {
                    teller.tell(Event::Trouble(error));
                    break;
                }
            }
            load_flathub(&state).await;
        }
        Job::Open(arguments) => {
            let arguments: Vec<&std::ffi::OsStr> = arguments.iter().map(AsRef::as_ref).collect();
            if let Err(error) = gio::Subprocess::newv(&arguments, gio::SubprocessFlags::NONE) {
                teller.tell(Event::Trouble(error.message().to_string()));
            }
        }
        Job::AddWeb { key, name, url } => {
            let error = match webapps::add(&state.data, &name, &url, &browser()) {
                Ok(_) => None,
                Err(error) => Some(error.to_string()),
            };
            teller.tell(Event::Web(webapps::apps(&state.data)));
            teller.tell(Event::Finished { id: key, error });
        }
        Job::RemoveWeb(id) => {
            let error = webapps::remove(&state.data, &id)
                .err()
                .map(|e| e.to_string());
            teller.tell(Event::Web(webapps::apps(&state.data)));
            teller.tell(Event::Finished {
                id: format!("web:{id}"),
                error,
            });
        }
        Job::Picture(address) => {
            let picture = match state.client.get(&address, PICTURES).await {
                Ok(reply) => decode(&reply.body),
                Err(_) => None,
            };
            teller.tell(Event::Picture(address, picture));
        }
        Job::Permissions { id, installed } => {
            let found = match permissions_command(&id, installed) {
                Some(arguments) => command(&arguments).await.ok(),
                None => None,
            };
            teller.tell(Event::Permissions(
                id,
                found.map(|text| permissions::read(&text)),
            ));
        }
        Job::Index(text) => {
            // Without it the overview offers nothing new, which is no reason to bother anyone.
            let file = crate::search_provider::path();
            let written = gio::spawn_blocking(move || {
                file.parent()
                    .map_or(Ok(()), std::fs::create_dir_all)
                    .and_then(|()| std::fs::write(&file, text))
            })
            .await;
            if let Ok(Err(error)) = written {
                eprintln!("nodalix-store: the search index was not written: {error}");
            }
        }
    }
}

pub fn decode(bytes: &[u8]) -> Option<Rgba> {
    let picture = image::load_from_memory(bytes).ok()?.to_rgba8();
    Some(Rgba {
        size: [picture.width() as usize, picture.height() as usize],
        pixels: picture.into_raw(),
    })
}

/// Prefer the system or Store browser, then the external copy.
pub fn browser() -> String {
    if glib::find_program_in_path("brujula").is_some() {
        return "brujula".into();
    }
    let appimage = glib::home_dir().join("Applications/brujula.AppImage");
    if appimage.is_file() {
        return appimage.to_string_lossy().into_owned();
    }
    crate::launcher::discover(&glib::user_data_dir(), ["nodalia:brujula"])
        .remove("nodalia:brujula")
        .map_or_else(|| "brujula".into(), |copy| copy.program)
}

pub fn has_browser() -> bool {
    glib::find_program_in_path("brujula").is_some()
        || glib::home_dir()
            .join("Applications/brujula.AppImage")
            .is_file()
}

/// Runs a command and waits for it, with its last line as the reason when it fails.
async fn command(arguments: &[&str]) -> Result<String, String> {
    let arguments: Vec<&std::ffi::OsStr> = arguments.iter().map(std::ffi::OsStr::new).collect();
    let process = gio::Subprocess::newv(
        &arguments,
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_PIPE,
    )
    .map_err(|e| e.message().to_string())?;
    let (output, errors) = process
        .communicate_utf8_future(None)
        .await
        .map_err(|e| e.message().to_string())?;
    let output = output.map(String::from).unwrap_or_default();
    if process.is_successful() {
        return Ok(output);
    }
    let errors = errors.map(String::from).unwrap_or_default();
    Err(errors
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("The command failed")
        .to_string())
}

async fn load_state(state: &State) {
    let Some(nxpm) = &state.nxpm else {
        return;
    };
    let mut listed = Vec::new();
    for source in ["nodalia", "vendor", "release", "tool"] {
        match nxpm.catalog(source).await {
            Ok(rows) => listed.extend(rows),
            // An older NXPM has fewer sources: the rest still works.
            Err(error) if source == "nodalia" => state.teller.tell(Event::Trouble(error)),
            Err(_) => {}
        }
    }
    for row in listed
        .iter_mut()
        .filter(|r| r.source == "vendor" && r.installed)
    {
        if let Some(icon) = installed_icon(&state.data, &row.id) {
            row.icon_name = icon;
        }
    }
    let mut installed = Vec::new();
    for source in ["flatpak", "appimage"] {
        if let Ok(mut rows) = nxpm.installed(source).await {
            // NXPM's own words for a file the person added are in English only.
            for row in rows.iter_mut().filter(|r| r.source == "appimage") {
                row.summary = tr("Added from a file").to_string();
            }
            installed.extend(rows);
        }
    }
    let ids = listed
        .iter()
        .filter(|row| row.source == "nodalia" && !row.installed)
        .map(|row| row.id.as_str());
    state
        .teller
        .tell(Event::External(crate::launcher::discover(&state.data, ids)));
    state.teller.tell(Event::State { listed, installed });
}

/// The icon the menu entry of an installed vendor app points at.
fn installed_icon(data: &Path, id: &str) -> Option<String> {
    let slug = id.strip_prefix("vendor:")?;
    let entry = data.join(format!(
        "applications/os.nodalix.nxpm.vendor-{slug}.desktop"
    ));
    let text = std::fs::read_to_string(entry).ok()?;
    let icon = text.lines().find_map(|line| line.strip_prefix("Icon="))?;
    (icon.starts_with('/') && icon.ends_with(".png")).then(|| icon.to_string())
}

async fn load_flathub(state: &State) {
    let system = Path::new("/var/lib/flatpak");
    let Some(found) = flathub::find(&state.data, system) else {
        state.teller.tell(Event::NoFlathub);
        return;
    };
    let language = language();
    let read = found.clone();
    // Reading it takes a moment; NXPM's answers must not wait for it.
    let components = gio::spawn_blocking(move || {
        flathub::open(&read)
            .map(|text| appstream::parse(text, language))
            .unwrap_or_default()
    })
    .await
    .unwrap_or_default();
    state
        .teller
        .tell(Event::Flathub(components, found.icons.clone()));
}

async fn check_brujula(teller: &Teller<Event>) {
    if !Path::new(INDEPENDENT).is_file() {
        return;
    }
    let version = command(&["/usr/bin/python", INDEPENDENT, "check"])
        .await
        .ok()
        .and_then(|out| serde_json::from_str::<serde_json::Value>(&out).ok())
        .and_then(|data| data["updates"][0]["version"].as_str().map(String::from));
    teller.tell(Event::Brujula(version));
}

/// Flatpaks of the system installation are changed by flatpak itself, which asks the
/// administrator when it must; NXPM only changes the person's own.
fn system_flatpak<'a>(id: &'a str, change: &Change) -> Option<Vec<&'a str>> {
    let reference = id.strip_prefix("flatpak:system:")?;
    let verb = match change {
        Change::Install => return None,
        Change::Remove => "uninstall",
        Change::Update => "update",
    };
    Some(vec![
        "flatpak",
        verb,
        "--system",
        "-y",
        "--noninteractive",
        reference,
    ])
}

/// How flatpak is asked what an app may reach: what it has if it is here, what it would get if not.
fn permissions_command(id: &str, installed: bool) -> Option<Vec<&str>> {
    let mut parts = id.strip_prefix("flatpak:")?.splitn(2, ':');
    let scope = match parts.next()? {
        "user" => "--user",
        "system" => "--system",
        _ => return None,
    };
    let reference = parts.next().filter(|r| !r.starts_with('-'))?;
    Some(if installed {
        vec!["flatpak", "info", scope, "--show-permissions", reference]
    } else {
        vec![
            "flatpak",
            "remote-info",
            scope,
            "--show-metadata",
            "flathub",
            reference,
        ]
    })
}

/// The command that installs a `.flatpakref` or a bundle for the person.
fn flatpak_file(id: &str) -> Option<Vec<&str>> {
    let (kind, target) = if let Some(target) = id.strip_prefix(REF) {
        ("--from", target)
    } else {
        ("--bundle", id.strip_prefix(BUNDLE)?)
    };
    Some(vec![
        "flatpak",
        "install",
        "--user",
        "-y",
        "--noninteractive",
        kind,
        target,
    ])
}

/// Adds Flathub for the person if it is not there: apps and their runtimes come from it.
async fn with_flathub() -> Result<(), String> {
    let remotes = command(&["flatpak", "remotes", "--user", "--columns=name"]).await?;
    if !flathub::lists_flathub(&remotes) {
        command(&flathub::setup()[0]).await?;
    }
    Ok(())
}

/// How a file the person chose is added: the kind NXPM imports it as.
pub fn import_kind(path: &str) -> Option<&'static str> {
    let lower = path.to_lowercase();
    if lower.ends_with(".appimage") {
        Some("appimage")
    } else if lower.ends_with(".deb") {
        Some("deb")
    } else {
        None
    }
}

async fn change_app(state: &State, id: &str, change: Change) -> Result<(), String> {
    // The launcher may have completed an installation while this job was queued.
    if change == Change::Install
        && id.starts_with("nodalia:")
        && crate::launcher::discover(&state.data, [id]).contains_key(id)
    {
        return Err(tr("Already installed outside the Store").to_string());
    }
    let teller = &state.teller;
    if let Some(path) = id.strip_prefix(IMPORT) {
        let kind = import_kind(path).ok_or("NXPM")?;
        let nxpm = state.nxpm.as_ref().ok_or("NXPM")?;
        return follow(teller, nxpm, id, "Import", Some((kind, path).to_variant())).await;
    }
    if let Some(arguments) = flatpak_file(id) {
        teller.tell(Event::Progress {
            id: id.to_string(),
            progress: -1.0,
            message: String::new(),
        });
        with_flathub().await?;
        return command(&arguments).await.map(drop);
    }
    if let Some(arguments) = system_flatpak(id, &change) {
        teller.tell(Event::Progress {
            id: id.to_string(),
            progress: -1.0,
            message: String::new(),
        });
        return command(&arguments).await.map(drop);
    }
    let nxpm = state.nxpm.as_ref().ok_or("NXPM")?;
    if id.starts_with("flatpak:user:") && change == Change::Install {
        with_flathub().await?;
    }
    let source = id.split(':').next().unwrap_or("");
    let (method, arguments) = match change {
        Change::Install => ("Install", (id, source).to_variant()),
        Change::Remove => ("Remove", (id, source).to_variant()),
        Change::Update => ("Update", (id,).to_variant()),
    };
    follow(teller, nxpm, id, method, Some(arguments)).await
}

/// Starts a transaction and tells how it goes until it ends.
async fn follow(
    teller: &Teller<Event>,
    nxpm: &Nxpm,
    id: &str,
    method: &str,
    arguments: Option<glib::Variant>,
) -> Result<(), String> {
    let transaction = nxpm.start(method, arguments).await?;
    let told = RefCell::new(None);
    loop {
        let now = nxpm.transaction(&transaction).await?;
        if now.over() {
            return match now.state.as_str() {
                "succeeded" => Ok(()),
                _ if !now.error.is_empty() => Err(now.error),
                _ => Err(now.message),
            };
        }
        if told.borrow().as_ref() != Some(&now) {
            teller.tell(Event::Progress {
                id: id.to_string(),
                progress: now.progress as f32,
                message: now.message.clone(),
            });
            told.replace(Some(now));
        }
        glib::timeout_future(Duration::from_millis(350)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flatpak_is_only_given_what_it_expects() {
        assert_eq!(
            flatpak_file("ref:/home/a/-x.flatpakref").unwrap().last(),
            Some(&"/home/a/-x.flatpakref")
        );
        assert_eq!(
            flatpak_file("bundle:/home/a/x.flatpak").unwrap()[5],
            "--bundle"
        );
        assert_eq!(flatpak_file("flatpak:user:app/x"), None);
        assert_eq!(
            permissions_command("flatpak:user:app/org.x/x86_64/stable", true).unwrap()[1],
            "info"
        );
        assert_eq!(
            permissions_command("flatpak:system:app/org.x/x86_64/stable", false).unwrap()[2],
            "--system"
        );
        assert_eq!(permissions_command("flatpak:user:--evil", true), None);
        assert_eq!(permissions_command("nodalia:letra", true), None);
    }
}
