// SPDX-License-Identifier: GPL-3.0-or-later
//! The computer Archivador looks at: the home folder, what is on another machine, and the small
//! files it keeps its settings, favourites and servers in.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use archivador_core::bookmarks::{self, Bookmark};
use archivador_core::settings::Settings;
use archivador_core::trash::Trash;
use archivador_core::{cloud, servers};

/// The place that stands for the trash in the history and in the sidebar.
pub const TRASH: &str = "trash:///";
/// The place that stands for the files opened lately.
pub const RECENT: &str = "recent:///";

pub fn home() -> PathBuf {
    glib::home_dir()
}

pub fn is_trash(path: &Path) -> bool {
    path == Path::new(TRASH)
}

pub fn is_recent(path: &Path) -> bool {
    path == Path::new(RECENT)
}

/// A place that is not a folder on disk, so nothing is made, pasted or dropped in it.
pub fn is_virtual(path: &Path) -> bool {
    is_trash(path) || is_recent(path)
}

/// Whether `path` is on another machine (the cloud, a network share, SSH, GVfs): looking at a
/// file there takes as long as the network does. The mount table is read again after a few
/// seconds, so a drive that was just connected is noticed and the list is not read for every file.
pub fn is_remote(path: &Path) -> bool {
    thread_local! {
        static MOUNTS: RefCell<Option<(Instant, Vec<PathBuf>)>> = const { RefCell::new(None) };
    }
    MOUNTS.with(|cache| {
        let mut cache = cache.borrow_mut();
        let fresh = cache
            .as_ref()
            .is_some_and(|(read, _)| read.elapsed() < Duration::from_secs(5));
        if !fresh {
            let mounts = std::fs::read_to_string("/proc/self/mountinfo")
                .map(|info| cloud::remote_mounts(&info))
                .unwrap_or_default();
            *cache = Some((Instant::now(), mounts));
        }
        cache.as_ref().is_some_and(|(_, mounts)| {
            cloud::is_remote(
                mounts,
                &home(),
                &glib::user_runtime_dir().join("gvfs"),
                path,
            )
        })
    })
}

/// Whether `path` is a folder, without asking a server: a place in the cloud or on the network is
/// taken to be one (reading it says so if it is not), because looking at it on the thread that
/// draws the window waits as long as the network does, and for ever when a mount went away.
pub fn is_folder(path: &Path) -> bool {
    is_virtual(path) || is_remote(path) || path.is_dir()
}

/// Whether something is mounted at `path`.
pub fn is_mounted(path: &Path) -> bool {
    std::fs::read_to_string("/proc/self/mountinfo").is_ok_and(|info| cloud::is_mounted(&info, path))
}

pub fn trash() -> Trash {
    Trash::new(&glib::user_data_dir())
}

/// Where the desktop keeps the list of the files opened lately.
pub fn recent_list() -> PathBuf {
    glib::user_data_dir().join("recently-used.xbel")
}

/// `$XDG_STATE_HOME`, which glib has no function for.
pub fn state_dir() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home().join(".local/state"))
}

fn write(file: PathBuf, text: String) {
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(file, text);
}

fn config(name: &str) -> PathBuf {
    glib::user_config_dir().join("nodalix").join(name)
}

fn bookmarks_file() -> PathBuf {
    glib::user_config_dir().join("gtk-3.0").join("bookmarks")
}

pub fn load_bookmarks() -> Vec<Bookmark> {
    bookmarks::parse(&std::fs::read_to_string(bookmarks_file()).unwrap_or_default())
}

pub fn save_bookmarks(list: &[Bookmark]) {
    write(bookmarks_file(), bookmarks::serialize(list));
}

pub fn load_servers() -> Vec<String> {
    servers::parse(&std::fs::read_to_string(config("archivador-servers")).unwrap_or_default())
}

pub fn save_servers(list: &[String]) {
    write(config("archivador-servers"), servers::serialize(list));
}

pub fn load_settings() -> Settings {
    std::fs::read_to_string(config("archivador.json"))
        .map_or_else(|_| Settings::default(), |t| Settings::parse(&t))
}

pub fn save_settings(settings: &Settings) {
    write(config("archivador.json"), settings.to_text());
}

/// The cloud accounts Settings has set up.
pub fn load_clouds() -> Vec<cloud::Account> {
    std::fs::read_to_string(config("cloud.json"))
        .map(|text| cloud::parse(&text))
        .unwrap_or_default()
}

/// Runs `systemctl --user <action> <unit>`; the error is what it said.
pub fn systemctl(action: &str, unit: &str) -> Result<(), String> {
    let output = std::process::Command::new("systemctl")
        .args(["--user", action, unit])
        .output()
        .map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        let said = String::from_utf8_lossy(&output.stderr);
        Err(said.lines().next().unwrap_or("").trim().to_owned())
    }
}

/// Starts a program and leaves it running, reaped when it ends so it does not stay a zombie.
pub fn spawn(command: &mut std::process::Command) -> std::io::Result<()> {
    let mut child = command.spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// The name a folder goes by.
pub fn title_of(dir: &Path) -> String {
    if is_trash(dir) {
        crate::i18n::tr("Trash").to_owned()
    } else if is_recent(dir) {
        crate::i18n::tr("Recent").to_owned()
    } else if dir == home() {
        crate::i18n::tr("Home").to_owned()
    } else {
        dir.file_name()
            .map_or_else(|| "/".into(), |n| n.to_string_lossy().into_owned())
    }
}

/// `14:05` today, `3 Nov` this year, `3 Nov 2025` before.
pub fn modified_text(time: Option<std::time::SystemTime>) -> String {
    let Some(secs) = time
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_secs()).ok())
    else {
        return String::new();
    };
    let (Ok(date), Ok(now)) = (
        glib::DateTime::from_unix_local(secs),
        glib::DateTime::now_local(),
    ) else {
        return String::new();
    };
    let layout = if date.year() == now.year() && date.day_of_year() == now.day_of_year() {
        "%H:%M"
    } else if date.year() == now.year() {
        "%e %b"
    } else {
        "%e %b %Y"
    };
    date.format(layout)
        .map(|s| s.trim().to_owned())
        .unwrap_or_default()
}
