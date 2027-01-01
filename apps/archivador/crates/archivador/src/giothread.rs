// SPDX-License-Identifier: GPL-3.0-or-later
//! What needs GLib's main loop: drives and network shares, passwords to mount them, the
//! applications that open a file and the LocalSend service. All of it runs on a thread that turns
//! the default main context, and answers the window with events.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use archivador_core::localsend;
use egui::Context;
use gio::prelude::*;

use crate::i18n::{fmt, tr};

/// A drive or share in the sidebar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub name: String,
    /// Where it is mounted; `None` for a drive that is not.
    pub path: Option<PathBuf>,
    /// The id of a drive that is not mounted, to mount it with.
    pub volume: Option<String>,
    /// The address of a network share that is mounted.
    pub uri: Option<String>,
    pub network: bool,
    pub ejectable: bool,
}

/// What a mount asks for.
#[derive(Debug, Clone)]
pub enum Ask {
    Password {
        message: String,
        user: String,
        domain: String,
        need_user: bool,
        need_domain: bool,
        anonymous: bool,
    },
    Question {
        message: String,
        choices: Vec<String>,
    },
}

/// The person's answer to an [`Ask`].
#[derive(Debug, Clone)]
pub enum Reply {
    Password {
        user: String,
        domain: String,
        password: String,
        anonymous: bool,
        remember: bool,
    },
    Choice(i32),
    Cancel,
}

/// An application that can open a file.
#[derive(Debug, Clone)]
pub struct App {
    pub id: String,
    pub name: String,
    /// A file with its icon, when one was found.
    pub icon: Option<PathBuf>,
    pub recommended: bool,
    pub default: bool,
}

#[derive(Debug)]
pub enum Event {
    Devices(Vec<Device>),
    /// A drive was mounted; go there.
    Open(PathBuf),
    /// A server was mounted at this place, if it can be browsed.
    Server {
        uri: String,
        path: Option<PathBuf>,
    },
    /// A mount question, with the number to answer it by.
    Ask(u64, Ask),
    Apps {
        path: PathBuf,
        apps: Vec<App>,
    },
    Nearby(Option<Vec<localsend::Device>>),
    Toast(String),
    /// Something that was running is over.
    Done,
}

struct State {
    send: mpsc::Sender<Event>,
    ctx: Context,
    monitor: gio::VolumeMonitor,
    asked: Cell<u64>,
    operations: RefCell<HashMap<u64, gio::MountOperation>>,
    apps: RefCell<Vec<gio::AppInfo>>,
}

thread_local! {
    static STATE: RefCell<Option<std::rc::Rc<State>>> = const { RefCell::new(None) };
}

fn state() -> Option<std::rc::Rc<State>> {
    STATE.with_borrow(Clone::clone)
}

impl State {
    fn tell(&self, event: Event) {
        if self.send.send(event).is_ok() {
            self.ctx.request_repaint();
        }
    }
}

/// The handle the window keeps.
pub struct Gio {
    pub events: mpsc::Receiver<Event>,
    context: glib::MainContext,
}

impl Gio {
    /// Starts the thread. It reports the drives at once and whenever they change.
    pub fn start(ctx: Context) -> Self {
        let (send, events) = mpsc::channel();
        let context = glib::MainContext::default();
        let run = context.clone();
        let spawned = std::thread::Builder::new()
            .name("gio".into())
            .spawn(move || {
                let main = glib::MainLoop::new(Some(&run), false);
                let ran = run.with_thread_default(|| {
                    let monitor = gio::VolumeMonitor::get();
                    let state = std::rc::Rc::new(State {
                        send,
                        ctx,
                        monitor: monitor.clone(),
                        asked: Cell::new(0),
                        operations: RefCell::default(),
                        apps: RefCell::default(),
                    });
                    STATE.with_borrow_mut(|s| *s = Some(state));
                    watch(&monitor);
                    devices();
                    main.run();
                });
                if let Err(error) = ran {
                    eprintln!("gio: {error}");
                }
            });
        if let Err(error) = spawned {
            eprintln!("gio: {error}");
        }
        Self { events, context }
    }

    /// A handle with nothing behind it, for tests.
    #[cfg(test)]
    pub fn detached() -> Self {
        let (_, events) = mpsc::channel();
        Self {
            events,
            context: glib::MainContext::new(),
        }
    }

    fn run(&self, job: impl FnOnce() + Send + 'static) {
        // Spawned rather than invoked: it must never run on the window's thread.
        drop(self.context.spawn(async move { job() }));
    }

    pub fn mount_volume(&self, id: String) {
        self.run(move || mount_volume(&id));
    }

    pub fn mount_server(&self, uri: String) {
        self.run(move || mount_server(uri));
    }

    /// Unmounts the share or drive mounted at `path`, ejecting it when it can.
    pub fn eject(&self, path: PathBuf) {
        self.run(move || eject(&path));
    }

    pub fn answer(&self, id: u64, reply: Reply) {
        self.run(move || answer(id, reply));
    }

    /// Opens a file with the application the desktop uses for it.
    pub fn open(&self, path: PathBuf) {
        self.run(move || {
            let uri = gio::File::for_path(&path).uri();
            if let Err(error) =
                gio::AppInfo::launch_default_for_uri(&uri, gio::AppLaunchContext::NONE)
            {
                if let Some(state) = state() {
                    state.tell(Event::Toast(format!(
                        "{}: {}",
                        tr("Can't open this file"),
                        error.message()
                    )));
                }
            }
        });
    }

    /// Lists the applications that open `path`, answered with [`Event::Apps`].
    pub fn apps_for(&self, path: PathBuf, is_dir: bool) {
        self.run(move || apps_for(path, is_dir));
    }

    /// Opens `path` with the application of this id, from the last list.
    pub fn launch(&self, id: String, path: PathBuf) {
        self.run(move || {
            let Some(state) = state() else { return };
            let apps = state.apps.borrow();
            let Some(app) = apps.iter().find(|a| app_id(a) == id) else {
                return;
            };
            let file = gio::File::for_path(path);
            if let Err(error) = app.launch(&[file], gio::AppLaunchContext::NONE) {
                state.tell(Event::Toast(format!(
                    "{}: {error}",
                    fmt("Can't open {}", &app.display_name())
                )));
            }
        });
    }

    /// Asks the LocalSend service which devices are nearby, answered with [`Event::Nearby`].
    pub fn nearby(&self) {
        self.run(nearby);
    }

    /// Runs `work` on a thread and tells the window when it is over, with a message if it failed.
    pub fn blocking(&self, work: impl FnOnce() -> Option<Event> + Send + 'static) {
        self.run(move || {
            let Some(state) = state() else { return };
            let (send, ctx) = (state.send.clone(), state.ctx.clone());
            std::thread::spawn(move || {
                let event = work();
                for event in event.into_iter().chain([Event::Done]) {
                    let _ = send.send(event);
                }
                ctx.request_repaint();
            });
        });
    }
}

fn watch(monitor: &gio::VolumeMonitor) {
    monitor.connect_mount_added(|_, _| devices());
    monitor.connect_mount_removed(|_, _| devices());
    monitor.connect_mount_changed(|_, _| devices());
    monitor.connect_volume_added(|_, _| devices());
    monitor.connect_volume_removed(|_, _| devices());
    monitor.connect_volume_changed(|_, _| devices());
}

/// What tells one drive from another for as long as it is plugged in.
fn id_of(volume: &gio::Volume) -> String {
    volume
        .identifier("unix-device")
        .or_else(|| volume.uuid())
        .map_or_else(|| volume.name().into(), Into::into)
}

/// The mounted drives and shares, then the drives that are not.
fn devices() {
    let Some(state) = state() else { return };
    let mut found = Vec::new();
    for mount in state.monitor.mounts() {
        let Some(path) = mount.root().path() else {
            continue;
        };
        if mount.is_shadowed() || path == Path::new("/") {
            continue;
        }
        let network = mount.root().uri_scheme().is_some_and(|s| s != "file");
        found.push(Device {
            name: mount.name().into(),
            path: Some(path),
            volume: None,
            uri: network.then(|| mount.root().uri().into()),
            network,
            ejectable: mount.can_unmount() || mount.can_eject(),
        });
    }
    for volume in state.monitor.volumes() {
        if volume.get_mount().is_some() || !volume.can_mount() {
            continue;
        }
        found.push(Device {
            name: volume.name().into(),
            path: None,
            volume: Some(id_of(&volume)),
            uri: None,
            network: false,
            ejectable: false,
        });
    }
    state.tell(Event::Devices(found));
}

/// A mount operation that asks the window for what it needs.
fn operation() -> gio::MountOperation {
    let operation = gio::MountOperation::new();
    operation.connect_ask_password(|operation, message, user, domain, flags| {
        ask(
            operation,
            Ask::Password {
                message: message.to_owned(),
                user: user.to_owned(),
                domain: domain.to_owned(),
                need_user: flags.contains(gio::AskPasswordFlags::NEED_USERNAME),
                need_domain: flags.contains(gio::AskPasswordFlags::NEED_DOMAIN),
                anonymous: flags.contains(gio::AskPasswordFlags::ANONYMOUS_SUPPORTED),
            },
        );
    });
    operation.connect_local("ask-question", false, |values| {
        let operation = values[0].get::<gio::MountOperation>().ok()?;
        let message = values[1].get::<String>().unwrap_or_default();
        let choices = values[2].get::<Vec<String>>().unwrap_or_default();
        ask(&operation, Ask::Question { message, choices });
        None
    });
    operation
}

fn ask(operation: &gio::MountOperation, ask: Ask) {
    let Some(state) = state() else {
        operation.reply(gio::MountOperationResult::Aborted);
        return;
    };
    let id = state.asked.get() + 1;
    state.asked.set(id);
    state.operations.borrow_mut().insert(id, operation.clone());
    state.tell(Event::Ask(id, ask));
}

fn answer(id: u64, reply: Reply) {
    let Some(state) = state() else { return };
    let Some(operation) = state.operations.borrow_mut().remove(&id) else {
        return;
    };
    match reply {
        Reply::Password {
            user,
            domain,
            password,
            anonymous,
            remember,
        } => {
            operation.set_anonymous(anonymous);
            if !anonymous {
                operation.set_username(Some(&user));
                operation.set_domain(Some(&domain));
                operation.set_password(Some(&password));
                operation.set_password_save(if remember {
                    gio::PasswordSave::Permanently
                } else {
                    gio::PasswordSave::ForSession
                });
            }
            operation.reply(gio::MountOperationResult::Handled);
        }
        Reply::Choice(choice) => {
            operation.set_choice(choice);
            operation.reply(gio::MountOperationResult::Handled);
        }
        Reply::Cancel => operation.reply(gio::MountOperationResult::Aborted),
    }
}

/// The person was already told, or closed the password question.
fn quiet(error: &glib::Error) -> bool {
    error.matches(gio::IOErrorEnum::FailedHandled)
}

fn mount_volume(id: &str) {
    let Some(state) = state() else { return };
    let Some(volume) = state.monitor.volumes().into_iter().find(|v| id_of(v) == id) else {
        state.tell(Event::Done);
        return;
    };
    let mounting = volume.clone();
    let operation = operation();
    volume.mount(
        gio::MountMountFlags::NONE,
        Some(&operation),
        gio::Cancellable::NONE,
        move |result| {
            let Some(state) = self::state() else { return };
            match result {
                Ok(()) => {
                    if let Some(path) = mounting.get_mount().and_then(|m| m.root().path()) {
                        state.tell(Event::Open(path));
                    }
                }
                Err(error) if quiet(&error) => {}
                Err(error) => state.tell(Event::Toast(format!(
                    "{}: {}",
                    fmt("Can't mount {}", &mounting.name()),
                    error.message()
                ))),
            }
            state.tell(Event::Done);
            devices();
        },
    );
}

fn mount_server(uri: String) {
    let file = gio::File::for_uri(&uri);
    let operation = operation();
    let name = archivador_core::servers::label(&uri);
    let again = file.clone();
    file.mount_enclosing_volume(
        gio::MountMountFlags::NONE,
        Some(&operation),
        gio::Cancellable::NONE,
        move |result| {
            let Some(state) = state() else { return };
            match result {
                Ok(()) => state.tell(Event::Server {
                    uri,
                    path: again.path(),
                }),
                Err(error) if error.matches(gio::IOErrorEnum::AlreadyMounted) => {
                    state.tell(Event::Server {
                        uri,
                        path: again.path(),
                    });
                }
                Err(error) if quiet(&error) => {}
                Err(error) => state.tell(Event::Toast(format!(
                    "{}: {}",
                    fmt("Can't connect {}", &name),
                    error.message()
                ))),
            }
            state.tell(Event::Done);
        },
    );
}

fn eject(path: &Path) {
    let Some(state) = state() else { return };
    let Some(mount) = state
        .monitor
        .mounts()
        .into_iter()
        .find(|m| m.root().path().as_deref() == Some(path))
    else {
        return;
    };
    let name = mount.name();
    let done = move |result: Result<(), glib::Error>| {
        if let (Err(error), Some(state)) = (result, self::state()) {
            state.tell(Event::Toast(format!(
                "{}: {}",
                fmt("Can't unmount {}", &name),
                error.message()
            )));
        }
    };
    if mount.can_eject() {
        mount.eject_with_operation(
            gio::MountUnmountFlags::NONE,
            gio::MountOperation::NONE,
            gio::Cancellable::NONE,
            done,
        );
    } else {
        mount.unmount_with_operation(
            gio::MountUnmountFlags::NONE,
            gio::MountOperation::NONE,
            gio::Cancellable::NONE,
            done,
        );
    }
}

/// The type of the file as the desktop knows it, from its content when the name does not say.
fn content_type(path: &Path, is_dir: bool) -> glib::GString {
    if is_dir {
        return "inode/directory".into();
    }
    gio::File::for_path(path)
        .query_info(
            "standard::content-type",
            gio::FileQueryInfoFlags::NONE,
            gio::Cancellable::NONE,
        )
        .ok()
        .and_then(|info| info.content_type())
        .unwrap_or_else(|| gio::content_type_guess(Some(path), None::<&[u8]>).0)
}

fn app_id(app: &gio::AppInfo) -> String {
    app.id()
        .map_or_else(|| app.display_name().into(), Into::into)
}

/// The applications for a type: the one the desktop uses first, then those recommended for it,
/// then every other, by name.
fn apps_for(path: PathBuf, is_dir: bool) {
    let Some(state) = state() else { return };
    let kind = content_type(&path, is_dir);
    let default = gio::AppInfo::default_for_type(&kind, false).map(|a| app_id(&a));
    let mut recommended = gio::AppInfo::recommended_for_type(&kind);
    if let Some(default) = &default {
        if let Some(at) = recommended.iter().position(|a| &app_id(a) == default) {
            let app = recommended.remove(at);
            recommended.insert(0, app);
        } else if let Some(app) = gio::AppInfo::default_for_type(&kind, false) {
            recommended.insert(0, app);
        }
    }
    recommended.retain(AppInfoExt::should_show);
    let taken: Vec<String> = recommended.iter().map(app_id).collect();
    let mut others = gio::AppInfo::all();
    others.retain(|app| app.should_show() && !taken.contains(&app_id(app)));
    others.sort_by_key(|app| app.display_name().to_lowercase());

    let theme = icon_theme();
    let describe = |app: &gio::AppInfo, recommended: bool| {
        let id = app_id(app);
        App {
            default: default.as_deref() == Some(id.as_str()),
            name: app.display_name().into(),
            icon: app.icon().and_then(|icon| icon_file(&icon, &theme)),
            recommended,
            id,
        }
    };
    let apps = recommended
        .iter()
        .map(|a| describe(a, true))
        .chain(others.iter().map(|a| describe(a, false)))
        .collect();
    *state.apps.borrow_mut() = recommended.into_iter().chain(others).collect();
    state.tell(Event::Apps { path, apps });
}

const GLASS: &str = "Nodalix-Icons";

/// The icon theme the system has chosen.
fn icon_theme() -> String {
    gio::SettingsSchemaSource::default()
        .and_then(|source| source.lookup("org.gnome.desktop.interface", true))
        .filter(|schema| schema.has_key("icon-theme"))
        .map(|schema| {
            gio::Settings::new_full(&schema, None::<&gio::SettingsBackend>, None)
                .string("icon-theme")
                .to_string()
        })
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| GLASS.to_owned())
}

/// In Open With, Plano overrides just the suite apps. Keep the rest of the
/// Cristal artwork in the same order as in the dock.
fn app_themes(theme: &str) -> impl Iterator<Item = &str> {
    [
        Some(theme),
        theme.starts_with("Nodalix-Icons-").then_some(GLASS),
        (theme != "hicolor").then_some("hicolor"),
    ]
    .into_iter()
    .flatten()
}

/// The file behind an application's icon: the file itself, or the one the icon theme has.
fn icon_file(icon: &gio::Icon, theme: &str) -> Option<PathBuf> {
    if let Some(file) = icon.downcast_ref::<gio::FileIcon>() {
        return file.file().path();
    }
    let themed = icon.downcast_ref::<gio::ThemedIcon>()?;
    let mut roots = vec![glib::user_data_dir().join("icons")];
    roots.extend(
        glib::system_data_dirs()
            .into_iter()
            .map(|d| d.join("icons")),
    );
    for name in themed.names() {
        for theme in app_themes(theme) {
            for root in &roots {
                let base = root.join(theme);
                for sub in [
                    "scalable/apps",
                    "apps/scalable",
                    "128x128/apps",
                    "96x96/apps",
                    "64x64/apps",
                    "apps/64",
                    "48x48/apps",
                    "apps/48",
                ] {
                    for extension in ["svg", "png"] {
                        let file = base.join(sub).join(format!("{name}.{extension}"));
                        if file.is_file() {
                            return Some(file);
                        }
                    }
                }
            }
        }
        for data in glib::system_data_dirs() {
            for extension in ["svg", "png", "xpm"] {
                let file = data.join("pixmaps").join(format!("{name}.{extension}"));
                if file.is_file() {
                    return Some(file);
                }
            }
        }
    }
    None
}

fn nearby() {
    let answer = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).and_then(|bus| {
        bus.call_sync(
            Some(localsend::BUS_NAME),
            localsend::OBJECT_PATH,
            localsend::INTERFACE,
            "GetStatus",
            None,
            None,
            gio::DBusCallFlags::NONE,
            3000,
            gio::Cancellable::NONE,
        )
    });
    let devices = answer
        .ok()
        .map(|reply| reply.child_value(0).get::<String>().unwrap_or_default())
        .map(|json| localsend::devices(&json).unwrap_or_default());
    if let Some(state) = state() {
        state.tell(Event::Nearby(devices));
    }
}

#[cfg(test)]
mod icon_tests {
    use super::*;

    #[test]
    fn application_picker_respects_the_flat_overlay_and_custom_themes() {
        let flat = "Nodalix-Icons-Flat";
        assert_eq!(app_themes(GLASS).collect::<Vec<_>>(), [GLASS, "hicolor"]);
        assert_eq!(
            app_themes(flat).collect::<Vec<_>>(),
            [flat, GLASS, "hicolor"]
        );
        assert_eq!(
            app_themes("Custom").collect::<Vec<_>>(),
            ["Custom", "hicolor"]
        );
        assert_eq!(app_themes("hicolor").collect::<Vec<_>>(), ["hicolor"]);
    }
}
