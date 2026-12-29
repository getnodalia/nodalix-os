//! Evolution Data Server over D-Bus: the calendars and task lists of the session, and what is in
//! them.
//!
//! Every call here waits for its answer, so the apps make them off the main thread.

use std::collections::HashMap;
use std::sync::Mutex;

use glib::variant::{ObjectPath, ToVariant};
use glib::Variant;

const PREFIX: &str = "org.gnome.evolution.dataserver";
const SOURCES_PATH: &str = "/org/gnome/evolution/dataserver/SourceManager";
const FACTORY_PATH: &str = "/org/gnome/evolution/dataserver/CalendarFactory";
const TIMEOUT: i32 = 30_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl From<glib::Error> for Error {
    fn from(mut error: glib::Error) -> Self {
        gio::DBusError::strip_remote_error(&mut error);
        Self(error.message().to_string())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Events,
    Tasks,
}

impl Kind {
    /// The section of a source's settings that makes it one of these.
    fn section(self) -> &'static str {
        match self {
            Self::Events => "Calendar",
            Self::Tasks => "Task List",
        }
    }
}

/// A calendar or a task list.
#[derive(Clone, Debug)]
pub struct Source {
    pub uid: String,
    pub name: String,
    /// The name of the account it comes from, when it is not one of this computer's own.
    pub account: String,
    /// `#rrggbb`.
    pub color: String,
    /// Whether its items are shown.
    pub shown: bool,
    pub removable: bool,
    path: String,
    data: String,
}

impl Source {
    /// A list with no service behind it, for the apps' own tests.
    pub fn sample(uid: &str, name: &str, color: &str) -> Self {
        Self {
            uid: uid.to_string(),
            name: name.to_string(),
            account: String::new(),
            color: color.to_string(),
            shown: true,
            removable: true,
            path: String::new(),
            data: String::new(),
        }
    }
}

#[derive(Clone)]
struct Opened {
    bus: String,
    path: String,
    writable: bool,
}

pub struct Eds {
    bus: gio::DBusConnection,
    sources: String,
    factory: String,
    subscribe: bool,
    opened: Mutex<HashMap<(Kind, String), Opened>>,
}

/// The newest `…dataserver.<service><version>` among the names on the bus.
fn newest(names: &[String], service: &str) -> Option<String> {
    let prefix = format!("{PREFIX}.{service}");
    names
        .iter()
        .filter_map(|n| Some((n.strip_prefix(&prefix)?.parse::<u32>().ok()?, n)))
        .max()
        .map(|(_, n)| n.clone())
}

fn call(
    bus: &gio::DBusConnection,
    to: (&str, &str, &str),
    method: &str,
    args: Option<&Variant>,
) -> Result<Variant, Error> {
    let (name, path, interface) = to;
    Ok(bus.call_sync(
        Some(name),
        path,
        interface,
        method,
        args,
        None,
        gio::DBusCallFlags::NONE,
        TIMEOUT,
        gio::Cancellable::NONE,
    )?)
}

/// The settings of a source, from the key file the server publishes.
fn read_source(
    kind: Kind,
    uid: &str,
    data: &str,
    removable: bool,
    path: &str,
) -> Option<(Source, String)> {
    let file = glib::KeyFile::new();
    file.load_from_data(data, glib::KeyFileFlags::KEEP_TRANSLATIONS)
        .ok()?;
    let section = kind.section();
    if !file.has_group(section) || !file.boolean("Data Source", "Enabled").unwrap_or(true) {
        return None;
    }
    let name = file
        .locale_string("Data Source", "DisplayName", None)
        .map(|s| s.to_string())
        .unwrap_or_default();
    let parent = file
        .string("Data Source", "Parent")
        .map(|s| s.to_string())
        .unwrap_or_default();
    let color = file
        .string(section, "Color")
        .map(|s| s.to_string())
        .ok()
        .filter(|c| is_color(c))
        .unwrap_or_else(|| "#62a0ea".to_string());
    Some((
        Source {
            uid: uid.to_string(),
            name,
            account: String::new(),
            color,
            shown: file.boolean(section, "Selected").unwrap_or(true),
            removable,
            path: path.to_string(),
            data: data.to_string(),
        },
        parent,
    ))
}

/// Colours are put into style sheets, so only `#rrggbb` gets through.
pub fn is_color(text: &str) -> bool {
    text.len() == 7 && text.starts_with('#') && text[1..].chars().all(|c| c.is_ascii_hexdigit())
}

fn source_data(kind: Kind, name: &str, color: &str) -> String {
    let file = glib::KeyFile::new();
    file.set_string("Data Source", "DisplayName", name);
    file.set_string("Data Source", "Parent", "local-stub");
    file.set_boolean("Data Source", "Enabled", true);
    file.set_string(kind.section(), "BackendName", "local");
    file.set_string(kind.section(), "Color", color);
    file.set_boolean(kind.section(), "Selected", true);
    file.to_data().to_string()
}

impl Eds {
    pub fn connect() -> Result<Self, Error> {
        let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
        let mut names = Vec::new();
        for method in ["ListActivatableNames", "ListNames"] {
            let reply = call(
                &bus,
                (
                    "org.freedesktop.DBus",
                    "/org/freedesktop/DBus",
                    "org.freedesktop.DBus",
                ),
                method,
                None,
            )?;
            if let Some((list,)) = reply.get::<(Vec<String>,)>() {
                names.extend(list);
            }
        }
        let missing = || Error("Evolution Data Server is not installed.".to_string());
        Ok(Self {
            sources: newest(&names, "Sources").ok_or_else(missing)?,
            factory: newest(&names, "Calendar").ok_or_else(missing)?,
            bus,
            subscribe: true,
            opened: Mutex::new(HashMap::new()),
        })
    }

    /// One-shot readers never start live views or receive the initial stream of objects.
    /// Use [Self::connect] for a client which also calls [Self::watch].
    pub fn connect_once() -> Result<Self, Error> {
        let mut reader = Self::connect()?;
        reader.subscribe = false;
        Ok(reader)
    }

    /// The calendars or task lists that are switched on, sorted by account and name.
    pub fn sources(&self, kind: Kind) -> Result<Vec<Source>, Error> {
        type Objects = HashMap<ObjectPath, HashMap<String, HashMap<String, Variant>>>;
        let reply = call(
            &self.bus,
            (
                &self.sources,
                SOURCES_PATH,
                "org.freedesktop.DBus.ObjectManager",
            ),
            "GetManagedObjects",
            None,
        )?;
        let (objects,) = reply
            .get::<(Objects,)>()
            .ok_or_else(|| Error("Unexpected answer from the calendar server.".to_string()))?;
        let mut names = HashMap::new();
        let mut found = Vec::new();
        for (path, interfaces) in &objects {
            let Some(properties) = interfaces.get(&format!("{PREFIX}.Source")) else {
                continue;
            };
            let text = |key: &str| properties.get(key).and_then(|v| v.get::<String>());
            let (Some(uid), Some(data)) = (text("UID"), text("Data")) else {
                continue;
            };
            let file = glib::KeyFile::new();
            if file
                .load_from_data(&data, glib::KeyFileFlags::KEEP_TRANSLATIONS)
                .is_ok()
            {
                if let Ok(name) = file.locale_string("Data Source", "DisplayName", None) {
                    names.insert(uid.clone(), name.to_string());
                }
            }
            let removable = interfaces.contains_key(&format!("{PREFIX}.Source.Removable"));
            if let Some(source) = read_source(kind, &uid, &data, removable, path.as_str()) {
                found.push(source);
            }
        }
        let mut sources: Vec<Source> = found
            .into_iter()
            .map(|(mut source, parent)| {
                if !parent.ends_with("-stub") {
                    source.account = names.get(&parent).cloned().unwrap_or_default();
                }
                source
            })
            .collect();
        sources.sort_by_cached_key(|s| (s.account.to_lowercase(), s.name.to_lowercase()));
        Ok(sources)
    }

    fn write_setting(
        &self,
        source: &Source,
        set: impl FnOnce(&glib::KeyFile),
    ) -> Result<(), Error> {
        let file = glib::KeyFile::new();
        file.load_from_data(&source.data, glib::KeyFileFlags::KEEP_TRANSLATIONS)?;
        set(&file);
        let data = file.to_data().to_string();
        call(
            &self.bus,
            (
                &self.sources,
                &source.path,
                &format!("{PREFIX}.Source.Writable"),
            ),
            "Write",
            Some(&(data,).to_variant()),
        )?;
        Ok(())
    }

    pub fn set_shown(&self, kind: Kind, source: &Source, shown: bool) -> Result<(), Error> {
        self.write_setting(source, |f| {
            f.set_boolean(kind.section(), "Selected", shown);
        })
    }

    pub fn set_name_and_color(
        &self,
        kind: Kind,
        source: &Source,
        name: &str,
        color: &str,
    ) -> Result<(), Error> {
        self.write_setting(source, |f| {
            f.set_string("Data Source", "DisplayName", name);
            if is_color(color) {
                f.set_string(kind.section(), "Color", color);
            }
        })
    }

    /// A new calendar or list kept on this computer; returns its identifier.
    pub fn create_source(&self, kind: Kind, name: &str, color: &str) -> Result<String, Error> {
        let uid = glib::uuid_string_random().to_string();
        let color = if is_color(color) { color } else { "#62a0ea" };
        let mut sources = HashMap::new();
        sources.insert(uid.clone(), source_data(kind, name, color));
        call(
            &self.bus,
            (
                &self.sources,
                SOURCES_PATH,
                &format!("{PREFIX}.SourceManager"),
            ),
            "CreateSources",
            Some(&(sources,).to_variant()),
        )?;
        Ok(uid)
    }

    pub fn remove_source(&self, source: &Source) -> Result<(), Error> {
        call(
            &self.bus,
            (
                &self.sources,
                &source.path,
                &format!("{PREFIX}.Source.Removable"),
            ),
            "Remove",
            None,
        )?;
        Ok(())
    }

    fn open(&self, kind: Kind, uid: &str) -> Result<Opened, Error> {
        let key = (kind, uid.to_string());
        if let Some(found) = self.opened.lock().ok().and_then(|o| o.get(&key).cloned()) {
            return Ok(found);
        }
        let method = match kind {
            Kind::Events => "OpenCalendar",
            Kind::Tasks => "OpenTaskList",
        };
        let reply = call(
            &self.bus,
            (
                &self.factory,
                FACTORY_PATH,
                &format!("{PREFIX}.CalendarFactory"),
            ),
            method,
            Some(&(uid,).to_variant()),
        )?;
        let text = |v: &Variant, i: usize| v.child_value(i).str().map(str::to_string);
        let (Some(path), Some(bus)) = (text(&reply, 0), text(&reply, 1)) else {
            return Err(Error(
                "Unexpected answer from the calendar server.".to_string(),
            ));
        };
        let interface = format!("{PREFIX}.Calendar");
        let reply = call(&self.bus, (&bus, &path, &interface), "Open", None)?;
        let writable = reply.get::<(Vec<String>,)>().is_some_and(|(list,)| {
            list.chunks(2)
                .any(|pair| pair[0] == "writable" && pair.get(1).is_some_and(|v| v == "true"))
        });
        if self.subscribe {
            // A view is what makes the server say when something changes.
            if let Ok(view) = call(
                &self.bus,
                (&bus, &path, &interface),
                "GetView",
                Some(&("#t",).to_variant()),
            ) {
                if let Some(view_path) = view.child_value(0).str() {
                    let _ = call(
                        &self.bus,
                        (&bus, view_path, &format!("{PREFIX}.CalendarView")),
                        "Start",
                        None,
                    );
                }
            }
        }
        let opened = Opened {
            bus,
            path,
            writable,
        };
        if let Ok(mut all) = self.opened.lock() {
            all.insert(key, opened.clone());
        }
        Ok(opened)
    }

    /// Calls a method of an opened calendar; if the server has since closed it, opens it again.
    fn on_calendar(
        &self,
        kind: Kind,
        uid: &str,
        method: &str,
        args: Option<&Variant>,
    ) -> Result<Variant, Error> {
        let interface = format!("{PREFIX}.Calendar");
        let opened = self.open(kind, uid)?;
        match call(
            &self.bus,
            (&opened.bus, &opened.path, &interface),
            method,
            args,
        ) {
            Err(error) if error.0.contains("No such") || error.0.contains("does not exist") => {
                if let Ok(mut all) = self.opened.lock() {
                    all.remove(&(kind, uid.to_string()));
                }
                let opened = self.open(kind, uid)?;
                call(
                    &self.bus,
                    (&opened.bus, &opened.path, &interface),
                    method,
                    args,
                )
            }
            other => other,
        }
    }

    pub fn writable(&self, kind: Kind, uid: &str) -> Result<bool, Error> {
        Ok(self.open(kind, uid)?.writable)
    }

    /// Everything in it, as iCalendar text.
    pub fn objects(&self, kind: Kind, uid: &str) -> Result<Vec<String>, Error> {
        let reply = self.on_calendar(kind, uid, "GetObjectList", Some(&("#t",).to_variant()))?;
        Ok(reply
            .get::<(Vec<String>,)>()
            .map(|r| r.0)
            .unwrap_or_default())
    }

    pub fn create(&self, kind: Kind, uid: &str, component: &str) -> Result<(), Error> {
        let args = (vec![component.to_string()], 0u32).to_variant();
        self.on_calendar(kind, uid, "CreateObjects", Some(&args))?;
        Ok(())
    }

    /// Replaces an item. With `one`, the component is a single occurrence of a series.
    pub fn modify(&self, kind: Kind, uid: &str, component: &str, one: bool) -> Result<(), Error> {
        let how = if one { "this" } else { "all" };
        let args = (vec![component.to_string()], how, 0u32).to_variant();
        self.on_calendar(kind, uid, "ModifyObjects", Some(&args))?;
        Ok(())
    }

    /// Removes an item: the whole of it, or with `rid` just that occurrence.
    pub fn remove(&self, kind: Kind, uid: &str, item: &str, rid: &str) -> Result<(), Error> {
        let how = if rid.is_empty() { "all" } else { "this" };
        let ids = vec![(item.to_string(), rid.to_string())];
        let args = (ids, how, 0u32).to_variant();
        self.on_calendar(kind, uid, "RemoveObjects", Some(&args))?;
        Ok(())
    }

    /// Calls `changed` on this thread's main loop whenever a calendar, a list or something in one
    /// of those opened changes. Keep what is returned: dropping it stops the calls.
    pub fn watch(&self, changed: impl Fn() + 'static) -> Vec<gio::SignalSubscription> {
        let changed = std::rc::Rc::new(changed);
        let view = format!("{PREFIX}.CalendarView");
        let subscribe = |interface: &str, path: Option<&str>| {
            let changed = changed.clone();
            self.bus.subscribe_to_signal(
                None,
                Some(interface),
                None,
                path,
                None,
                gio::DBusSignalFlags::NONE,
                move |signal| {
                    if !matches!(signal.signal_name, "Progress" | "Complete") {
                        changed();
                    }
                },
            )
        };
        vec![
            subscribe(&view, None),
            subscribe("org.freedesktop.DBus.ObjectManager", Some(SOURCES_PATH)),
            {
                let changed = changed.clone();
                self.bus.subscribe_to_signal(
                    None,
                    Some("org.freedesktop.DBus.Properties"),
                    Some("PropertiesChanged"),
                    None,
                    Some(&format!("{PREFIX}.Source")),
                    gio::DBusSignalFlags::NONE,
                    move |_| changed(),
                )
            },
        ]
    }
}

/// All the calendars or all the lists, with what is in the ones that are shown.
#[derive(Clone, Default)]
pub struct Snapshot {
    pub sources: Vec<Source>,
    /// Source identifier and its items as iCalendar text.
    pub objects: Vec<(String, Vec<String>)>,
    /// Identifiers of the sources that can be written to.
    pub writable: std::collections::HashSet<String>,
    /// What went wrong with the ones that could not be read.
    pub errors: Vec<String>,
}

impl Snapshot {
    pub fn source(&self, uid: &str) -> Option<&Source> {
        self.sources.iter().find(|s| s.uid == uid)
    }
}

impl Eds {
    /// Reads every source of this kind. One that fails (an account that is offline) is reported
    /// and does not take the others with it.
    pub fn snapshot(&self, kind: Kind) -> Result<Snapshot, Error> {
        let mut snapshot = Snapshot {
            sources: self.sources(kind)?,
            ..Snapshot::default()
        };
        for source in &snapshot.sources {
            if !source.shown && kind == Kind::Events {
                continue;
            }
            match self.objects(kind, &source.uid) {
                Ok(objects) => {
                    if self.writable(kind, &source.uid).unwrap_or(false) {
                        snapshot.writable.insert(source.uid.clone());
                    }
                    snapshot.objects.push((source.uid.clone(), objects));
                }
                Err(error) => snapshot.errors.push(format!("{}: {error}", source.name)),
            }
        }
        // A hidden calendar can still be written to.
        for source in &snapshot.sources {
            if !source.shown
                && kind == Kind::Events
                && self.writable(kind, &source.uid).unwrap_or(false)
            {
                snapshot.writable.insert(source.uid.clone());
            }
        }
        Ok(snapshot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_version_of_a_service_wins() {
        let names: Vec<String> = [
            "org.gnome.evolution.dataserver.Calendar7",
            "org.gnome.evolution.dataserver.Calendar8",
            "org.gnome.evolution.dataserver.CalendarX",
            "org.gnome.evolution.dataserver.Sources5",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(
            newest(&names, "Calendar").as_deref(),
            Some("org.gnome.evolution.dataserver.Calendar8")
        );
        assert_eq!(newest(&names, "AddressBook"), None);
    }

    #[test]
    fn a_source_is_read_from_its_key_file() {
        let data = source_data(Kind::Tasks, "Compras; casa", "#e01b24");
        let (source, parent) =
            read_source(Kind::Tasks, "u", &data, true, "/p").expect("a task list");
        assert_eq!(source.name, "Compras; casa");
        assert_eq!((source.color.as_str(), source.shown), ("#e01b24", true));
        assert_eq!(parent, "local-stub");
        assert!(read_source(Kind::Events, "u", &data, true, "/p").is_none());
    }

    #[test]
    fn only_plain_colors_are_taken() {
        assert!(is_color("#0a1B2c"));
        for bad in ["red", "#fff", "#12345g", "#123456;}*{", ""] {
            assert!(!is_color(bad), "{bad}");
        }
    }
}
