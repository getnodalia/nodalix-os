//! The desktop, on a thread of its own with a GLib loop: one running copy of each app, the
//! settings portal, choosing a folder, printing, showing a file in its folder and watching
//! folders. Nothing here blocks the window.

use std::cell::{Cell, RefCell};
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use gio::prelude::*;
use glib::variant::ToVariant;
use glib::VariantDict;

use crate::system::{System, NAMESPACES};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";

const APPLICATION: &str = r#"<node><interface name="org.freedesktop.Application">
<method name="Activate"><arg type="a{sv}" direction="in"/></method>
<method name="Open"><arg type="as" direction="in"/><arg type="a{sv}" direction="in"/></method>
<method name="ActivateAction"><arg type="s" direction="in"/><arg type="av" direction="in"/><arg type="a{sv}" direction="in"/></method>
</interface></node>"#;

/// What the desktop answers.
#[derive(Debug)]
pub enum Reply {
    /// The folder chosen, if one was.
    Folder(Option<PathBuf>),
    /// The files chosen; none when nothing was.
    Files(Vec<PathBuf>),
    /// Something in a watched folder changed.
    Changed,
    /// A request could not be carried out.
    Failed(Failed, String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failed {
    Choose,
    Print,
    Reveal,
    Open,
}

#[derive(Debug)]
pub(crate) enum Event {
    Appearance(System),
    Activate(Vec<String>),
    AppMenu(&'static str),
    Reply(Reply),
}

/// The way to the desktop.
pub struct Desktop {
    context: glib::MainContext,
    events: mpsc::Receiver<Event>,
    send: Sender,
}

#[derive(Clone)]
struct Sender {
    events: mpsc::Sender<Event>,
    wake: std::sync::Arc<dyn Fn() + Send + Sync>,
}

impl Sender {
    fn send(&self, event: Event) {
        // The window is gone when nobody listens, and then there is nobody to tell.
        if self.events.send(event).is_ok() {
            (self.wake)();
        }
    }

    fn reply(&self, reply: Reply) {
        self.send(Event::Reply(reply));
    }
}

impl Desktop {
    /// A desktop that nothing answers, for tests: what is asked of it is never carried out.
    pub(crate) fn detached() -> Self {
        let (events, receiver) = mpsc::channel();
        Self {
            context: glib::MainContext::new(),
            events: receiver,
            send: Sender {
                events,
                wake: std::sync::Arc::new(|| {}),
            },
        }
    }
}

/// Where a file chooser starts: a byte string ending in zero, as the portal wants paths.
fn start_in(options: &VariantDict, folder: Option<&Path>) {
    if let Some(folder) = folder {
        let mut bytes = folder.as_os_str().as_encoded_bytes().to_vec();
        bytes.push(0);
        options.insert_value("current_folder", &bytes.to_variant());
    }
}

/// A file or address as it was typed, made absolute so that another process reads it the same.
pub fn absolute(argument: &str) -> String {
    let file = gio::File::for_commandline_arg(argument);
    match file.path() {
        Some(path) => path.to_string_lossy().into_owned(),
        None => argument.to_string(),
    }
}

/// The object path of an application id, as `org.freedesktop.Application` wants it.
fn object_path(app_id: &str) -> String {
    format!("/{}", app_id.replace('.', "/").replace('-', "_"))
}

/// The action `open-page`, called with a page's name, as an argument of its own.
fn open_page(parameters: &glib::Variant) -> Option<String> {
    let name = parameters.try_child_value(0)?.get::<String>()?;
    let page = parameters.try_child_value(1)?;
    let page = page
        .try_child_value(0)?
        .try_child_value(0)?
        .get::<String>()?;
    (name == "open-page").then(|| format!("nodalix-action:open-page:{page}"))
}

/// `true` when this process now answers to `app_id`; `false` when another already does. With
/// `wait` it then stands in line, and answers once that one is gone.
fn claim(
    bus: &gio::DBusConnection,
    app_id: &str,
    wait: bool,
    sender: &Sender,
) -> Result<bool, glib::Error> {
    let node = gio::DBusNodeInfo::for_xml(APPLICATION)?;
    if let Some(interface) = node.lookup_interface("org.freedesktop.Application") {
        let sender = sender.clone();
        bus.register_object(&object_path(app_id), &interface)
            .method_call(move |_, _, _, _, method, parameters, invocation| {
                let arguments = match method {
                    "Open" => parameters
                        .child_value(0)
                        .get::<Vec<String>>()
                        .unwrap_or_default()
                        .iter()
                        .map(|uri| absolute(uri))
                        .collect(),
                    // An app that opens a page takes it as an action too.
                    "ActivateAction" => open_page(&parameters).into_iter().collect(),
                    _ => Vec::new(),
                };
                invocation.return_value(None);
                sender.send(Event::Activate(arguments));
            })
            .build()?;
    }
    // 4 is "do not queue"; the answer 1 is "you are its owner".
    let flags: u32 = if wait { 0 } else { 4 };
    let answer = bus.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "RequestName",
        Some(&(app_id, flags).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        2000,
        gio::Cancellable::NONE,
    )?;
    Ok(answer.child_value(0).get::<u32>() == Some(1))
}

fn hand_over(bus: &gio::DBusConnection, app_id: &str, arguments: &[String]) {
    let platform = VariantDict::new(None).end();
    let (method, parameters) = if arguments.is_empty() {
        ("Activate", glib::Variant::tuple_from_iter([platform]))
    } else {
        let uris: Vec<String> = arguments
            .iter()
            .map(|a| gio::File::for_commandline_arg(a).uri().to_string())
            .collect();
        (
            "Open",
            glib::Variant::tuple_from_iter([uris.to_variant(), platform]),
        )
    };
    if let Err(error) = bus.call_sync(
        Some(app_id),
        &object_path(app_id),
        "org.freedesktop.Application",
        method,
        Some(&parameters),
        None,
        gio::DBusCallFlags::NONE,
        5000,
        gio::Cancellable::NONE,
    ) {
        eprintln!("{app_id}: {error}");
    }
}

/// Hands `arguments` to the copy of `app_id` that is running, if one is, without becoming it.
/// `false` when none is.
pub fn tell_running(app_id: &str, arguments: &[String]) -> bool {
    let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else {
        return false;
    };
    let owned = bus.call_sync(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "NameHasOwner",
        Some(&(app_id,).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        2000,
        gio::Cancellable::NONE,
    );
    let running = owned.is_ok_and(|answer| answer.child_value(0).get::<bool>() == Some(true));
    if running {
        hand_over(&bus, app_id, arguments);
    }
    running
}

/// The native key is authoritative when available. A settings portal
/// may not export accents, or may round a named colour to a different RGB.
fn native_accent(current: &Rc<Cell<System>>, changes: &Sender) -> Option<gio::Settings> {
    let schema = gio::SettingsSchemaSource::default()?.lookup(NAMESPACES[1], true)?;
    if !schema.has_key("accent-color") {
        return None;
    }
    let settings = gio::Settings::new_full(&schema, gio::SettingsBackend::NONE, None);
    let value = current.clone();
    let changes = changes.clone();
    settings.connect_changed(Some("accent-color"), move |settings, key| {
        let mut next = value.get();
        if next.take(NAMESPACES[1], key, &settings.value(key)) {
            value.set(next);
            changes.send(Event::Appearance(next));
        }
    });
    let mut system = current.get();
    system.take(
        NAMESPACES[1],
        "accent-color",
        &settings.value("accent-color"),
    );
    current.set(system);
    Some(settings)
}

fn read_system(bus: &gio::DBusConnection) -> System {
    let mut system = System::default();
    let answer = bus.call_sync(
        Some(PORTAL),
        PORTAL_PATH,
        "org.freedesktop.portal.Settings",
        "ReadAll",
        Some(&(NAMESPACES.to_vec(),).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        1000,
        gio::Cancellable::NONE,
    );
    let Ok(answer) = answer else {
        return system;
    };
    for namespace in answer.child_value(0).iter() {
        let Some(name) = namespace.child_value(0).get::<String>() else {
            continue;
        };
        for setting in namespace.child_value(1).iter() {
            if let Some(key) = setting.child_value(0).get::<String>() {
                system.take(&name, &key, &setting.child_value(1));
            }
        }
    }
    system
}

/// Let the native window and the portal start in parallel. There is only one
/// handoff: a fast answer is used for the first frame and a slow one wakes the
/// already drawn window. Never block the UI waiting for the portal's timeout.
#[derive(Clone)]
pub(crate) struct InitialLook(Arc<Mutex<Option<System>>>);

impl InitialLook {
    pub(crate) fn take(self) -> System {
        self.0
            .lock()
            .ok()
            .and_then(|mut slot| slot.take())
            .unwrap_or_default()
    }

    fn publish(&self, system: System, sender: &Sender) {
        if let Ok(mut slot) = self.0.lock() {
            if slot.is_some() {
                *slot = Some(system);
                return;
            }
        }
        if system != System::default() {
            sender.send(Event::Appearance(system));
        }
    }

    fn pending() -> Self {
        Self(Arc::new(Mutex::new(Some(System::default()))))
    }
}

impl Desktop {
    /// Starts the desktop thread after single-instance arbitration. `None` when the app is
    /// already running: it has been handed `arguments` and this process has nothing to do. With
    /// `apart` there is no handing over, and the name is taken when it is free or becomes so.
    pub(crate) fn start(
        app_id: &'static str,
        arguments: &[String],
        apart: bool,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Option<(Self, InitialLook)> {
        let (events, received) = mpsc::channel();
        let send = Sender {
            events,
            wake: std::sync::Arc::new(wake),
        };
        let context = glib::MainContext::new();
        let (started, start) = mpsc::channel();
        let arguments = arguments.to_vec();
        let initial = InitialLook::pending();
        let thread = {
            let initial = initial.clone();
            let context = context.clone();
            let send = send.clone();
            std::thread::Builder::new()
                .name("desktop".into())
                .spawn(move || {
                    let run = context.clone();
                    // Failing to make the context this thread's leaves the app without a
                    // desktop, which it survives.
                    let result = context.with_thread_default(move || {
                        let main = glib::MainLoop::new(Some(&run), false);
                        let Ok(bus) =
                            gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)
                        else {
                            let _ = started.send(true);
                            let current = Rc::new(Cell::new(System::default()));
                            let _native = native_accent(&current, &send);
                            initial.publish(current.get(), &send);
                            main.run();
                            return;
                        };
                        match claim(&bus, app_id, apart, &send) {
                            Ok(true) => {}
                            Ok(false) if apart => {}
                            Ok(false) => {
                                hand_over(&bus, app_id, &arguments);
                                let _ = started.send(false);
                                return;
                            }
                            Err(error) => eprintln!("{app_id}: {error}"),
                        }
                        // Only the single-instance decision belongs on the startup path.
                        let _ = started.send(true);
                        let current = Rc::new(Cell::new(System::default()));
                        let changed = current.clone();
                        let native = native_accent(&current, &send);
                        let local = native.is_some();
                        let changes = send.clone();
                        let _subscription = bus.subscribe_to_signal(
                            Some(PORTAL),
                            Some("org.freedesktop.portal.Settings"),
                            Some("SettingChanged"),
                            Some(PORTAL_PATH),
                            None,
                            gio::DBusSignalFlags::NONE,
                            move |signal| {
                                let p = signal.parameters;
                                let (Some(namespace), Some(key)) = (
                                    p.child_value(0).get::<String>(),
                                    p.child_value(1).get::<String>(),
                                ) else {
                                    return;
                                };
                                if local && key == "accent-color" {
                                    return;
                                }
                                let mut system = changed.get();
                                if system.take(&namespace, &key, &p.child_value(2)) {
                                    changed.set(system);
                                    changes.send(Event::Appearance(system));
                                }
                            },
                        );
                        // Subscribe first so changes during ReadAll are queued on this
                        // context and applied after the initial snapshot.
                        let mut system = read_system(&bus);
                        if local {
                            system.accent = current.get().accent;
                        }
                        current.set(system);
                        initial.publish(system, &send);
                        main.run();
                    });
                    if let Err(error) = result {
                        eprintln!("{app_id}: {error}");
                    }
                })
        };
        match thread {
            Ok(_) if matches!(start.recv_timeout(Duration::from_secs(10)), Ok(false)) => {
                return None
            }
            // A desktop that does not answer is not a reason not to open.
            Ok(_) => {}
            Err(error) => eprintln!("{app_id}: {error}"),
        }
        Some((
            Self {
                context,
                events: received,
                send,
            },
            initial,
        ))
    }

    pub(crate) fn poll(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }

    fn on_thread(&self, work: impl FnOnce(&Sender) + Send + 'static) {
        let send = self.send.clone();
        self.context.invoke(move || work(&send));
    }

    pub(crate) fn app_menu(&self, items: Vec<crate::appmenu::Item>, enabled: bool) {
        self.on_thread(move |sender| {
            let sender = sender.clone();
            if let Err(error) = crate::appmenu::export(&items, enabled, move |name| {
                sender.send(Event::AppMenu(name));
            }) {
                eprintln!("Cannot export the app menu: {error}");
            }
        });
    }

    pub(crate) fn enable_app_menu(&self, enabled: bool) {
        self.on_thread(move |_| crate::appmenu::enable(enabled));
    }

    /// Asks for a folder, starting in `current`. Answered with [`Reply::Folder`].
    pub fn choose_folder(&self, title: &str, current: &Path) {
        let title = title.to_string();
        let current = current.to_path_buf();
        self.on_thread(move |send| {
            let options = VariantDict::new(None);
            options.insert("directory", true);
            options.insert("modal", true);
            start_in(&options, Some(&current));
            let done = send.clone();
            request(
                send,
                Failed::Choose,
                "org.freedesktop.portal.FileChooser",
                "OpenFile",
                options,
                None,
                move |options| {
                    glib::Variant::tuple_from_iter(["".to_variant(), title.to_variant(), options])
                },
                move |results| {
                    let folder = results
                        .and_then(|r| r.lookup::<Vec<String>>("uris").ok().flatten())
                        .and_then(|uris| uris.first().and_then(|u| gio::File::for_uri(u).path()));
                    done.reply(Reply::Folder(folder));
                },
            );
        });
    }

    /// Asks for files of the kinds in `types` (MIME types), shown as `kind`. Answered with
    /// [`Reply::Files`].
    pub fn choose_files(&self, title: &str, kind: &str, types: &'static [&'static str]) {
        let kind = kind.to_string();
        self.file_chooser("OpenFile", title, move |options| {
            options.insert("multiple", true);
            let patterns: Vec<(u32, String)> = types.iter().map(|t| (1, t.to_string())).collect();
            options.insert_value("filters", &vec![(kind, patterns)].to_variant());
        });
    }

    /// Asks for files of any kind, starting in `folder`. Answered with [`Reply::Files`].
    pub fn open_documents(&self, title: &str, folder: Option<&Path>) {
        let folder = folder.map(Path::to_path_buf);
        self.file_chooser("OpenFile", title, move |options| {
            options.insert("multiple", true);
            start_in(options, folder.as_deref());
        });
    }

    /// Asks where to save, suggesting `name` in `folder`. Answered with [`Reply::Files`]: the
    /// place chosen, or none. The dialog asks before an existing file is replaced.
    pub fn save_document(&self, title: &str, name: &str, folder: Option<&Path>) {
        let (name, folder) = (name.to_string(), folder.map(Path::to_path_buf));
        self.file_chooser("SaveFile", title, move |options| {
            options.insert("current_name", name.as_str());
            start_in(options, folder.as_deref());
        });
    }

    fn file_chooser(
        &self,
        method: &'static str,
        title: &str,
        set: impl FnOnce(&VariantDict) + Send + 'static,
    ) {
        let title = title.to_string();
        self.on_thread(move |send| {
            let options = VariantDict::new(None);
            options.insert("modal", true);
            set(&options);
            let done = send.clone();
            request(
                send,
                Failed::Choose,
                "org.freedesktop.portal.FileChooser",
                method,
                options,
                None,
                move |options| {
                    glib::Variant::tuple_from_iter(["".to_variant(), title.to_variant(), options])
                },
                move |results| {
                    let files = results
                        .and_then(|r| r.lookup::<Vec<String>>("uris").ok().flatten())
                        .unwrap_or_default()
                        .iter()
                        .filter_map(|u| gio::File::for_uri(u).path())
                        .collect();
                    done.reply(Reply::Files(files));
                },
            );
        });
    }

    /// Shows the print dialog for the PDF at `file`, which is removed once handed over.
    pub fn print(&self, title: &str, file: PathBuf) {
        let title = title.to_string();
        self.on_thread(move |send| {
            let opened = std::fs::File::open(&file).map_err(|e| e.to_string());
            let _ = std::fs::remove_file(&file);
            let fds = opened.and_then(|pdf| {
                let list = gio::UnixFDList::new();
                list.append(pdf.as_fd()).map_err(|e| e.to_string())?;
                Ok(list)
            });
            let fds = match fds {
                Ok(fds) => fds,
                Err(error) => return send.reply(Reply::Failed(Failed::Print, error)),
            };
            request(
                send,
                Failed::Print,
                "org.freedesktop.portal.Print",
                "Print",
                VariantDict::new(None),
                Some(fds),
                move |options| {
                    glib::Variant::tuple_from_iter([
                        "".to_variant(),
                        title.to_variant(),
                        glib::variant::Handle(0).to_variant(),
                        options,
                    ])
                },
                |_| {},
            );
        });
    }

    /// Asks the person which app opens the file at `path`, and opens it there.
    pub fn open_with(&self, path: &Path) {
        let path = path.to_path_buf();
        self.on_thread(move |send| {
            let fds = std::fs::File::open(&path)
                .map_err(|e| e.to_string())
                .and_then(|file| {
                    let list = gio::UnixFDList::new();
                    list.append(file.as_fd()).map_err(|e| e.to_string())?;
                    Ok(list)
                });
            let fds = match fds {
                Ok(fds) => fds,
                Err(error) => return send.reply(Reply::Failed(Failed::Open, error)),
            };
            let options = VariantDict::new(None);
            options.insert("ask", true);
            request(
                send,
                Failed::Open,
                "org.freedesktop.portal.OpenURI",
                "OpenFile",
                options,
                Some(fds),
                |options| {
                    glib::Variant::tuple_from_iter([
                        "".to_variant(),
                        glib::variant::Handle(0).to_variant(),
                        options,
                    ])
                },
                |_| {},
            );
        });
    }

    /// Opens a web address with what the person uses for it.
    pub fn open_uri(&self, uri: &str) {
        let uri = uri.to_string();
        self.on_thread(move |send| {
            let send = send.clone();
            gio::AppInfo::launch_default_for_uri_async(
                &uri,
                gio::AppLaunchContext::NONE,
                gio::Cancellable::NONE,
                move |result| {
                    if let Err(error) = result {
                        send.reply(Reply::Failed(Failed::Open, error.to_string()));
                    }
                },
            );
        });
    }

    /// Opens the folder that holds `path`, with it selected.
    pub fn reveal(&self, path: &Path) {
        let uri = gio::File::for_path(path).uri().to_string();
        self.on_thread(move |send| {
            let send = send.clone();
            let shown =
                gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).and_then(|bus| {
                    bus.call_sync(
                        Some("org.freedesktop.FileManager1"),
                        "/org/freedesktop/FileManager1",
                        "org.freedesktop.FileManager1",
                        "ShowItems",
                        Some(&(vec![uri], "").to_variant()),
                        None,
                        gio::DBusCallFlags::NONE,
                        10_000,
                        gio::Cancellable::NONE,
                    )
                });
            if let Err(error) = shown {
                send.reply(Reply::Failed(Failed::Reveal, error.to_string()));
            }
        });
    }

    /// Watches `folders`, in place of those watched before. Answered with [`Reply::Changed`].
    pub fn watch(&self, folders: Vec<PathBuf>) {
        thread_local! {
            static WATCHED: RefCell<Vec<gio::FileMonitor>> = const { RefCell::new(Vec::new()) };
        }
        self.on_thread(move |send| {
            let monitors = folders
                .iter()
                .filter_map(|folder| {
                    let monitor = gio::File::for_path(folder)
                        .monitor_directory(
                            gio::FileMonitorFlags::WATCH_MOVES,
                            gio::Cancellable::NONE,
                        )
                        .ok()?;
                    let send = send.clone();
                    monitor.connect_changed(move |_, _, _, _| send.reply(Reply::Changed));
                    Some(monitor)
                })
                .collect();
            WATCHED.with(|w| *w.borrow_mut() = monitors);
        });
    }
}

/// A portal request: listens for its response before asking, then calls `done` with the results,
/// or with nothing when the person cancelled.
#[allow(clippy::too_many_arguments)]
fn request(
    send: &Sender,
    failed: Failed,
    interface: &'static str,
    method: &'static str,
    options: VariantDict,
    fds: Option<gio::UnixFDList>,
    parameters: impl FnOnce(glib::Variant) -> glib::Variant,
    done: impl Fn(Option<VariantDict>) + 'static,
) {
    let bus = match gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) {
        Ok(bus) => bus,
        Err(error) => return send.reply(Reply::Failed(failed, error.to_string())),
    };
    let token = format!("nodalix{}", glib::monotonic_time());
    let Some(name) = bus.unique_name() else {
        return send.reply(Reply::Failed(failed, "no bus name".into()));
    };
    let handle = format!(
        "{PORTAL_PATH}/request/{}/{token}",
        name.trim_start_matches(':').replace('.', "_")
    );
    options.insert("handle_token", &token);
    let subscription: Rc<RefCell<Option<gio::SignalSubscription>>> = Rc::default();
    let held = subscription.clone();
    *subscription.borrow_mut() = Some(bus.subscribe_to_signal(
        Some(PORTAL),
        Some("org.freedesktop.portal.Request"),
        Some("Response"),
        Some(&handle),
        None,
        gio::DBusSignalFlags::NONE,
        move |signal| {
            let answered = signal.parameters.child_value(0).get::<u32>() == Some(0);
            done(answered.then(|| VariantDict::new(Some(&signal.parameters.child_value(1)))));
            // One answer per request: stop listening.
            held.borrow_mut().take();
        },
    ));
    let options = options.end();
    let result = bus.call_with_unix_fd_list_sync(
        Some(PORTAL),
        PORTAL_PATH,
        interface,
        method,
        Some(&parameters(options)),
        None,
        gio::DBusCallFlags::NONE,
        10_000,
        fds.as_ref(),
        gio::Cancellable::NONE,
    );
    if let Err(error) = result {
        subscription.borrow_mut().take();
        send.reply(Reply::Failed(failed, error.to_string()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_frame_takes_a_fast_reply_or_receives_a_late_one_once() {
        let desktop = Desktop::detached();
        let dark = System {
            dark: true,
            text_scale: 1.25,
            ..System::default()
        };
        let initial = InitialLook::pending();
        initial.publish(dark, &desktop.send);
        assert_eq!(initial.take(), dark);
        assert!(desktop.poll().is_none());

        let late = InitialLook::pending();
        assert_eq!(late.clone().take(), System::default());
        late.publish(dark, &desktop.send);
        assert!(matches!(desktop.poll(), Some(Event::Appearance(system)) if system == dark));
        assert!(desktop.poll().is_none());
    }

    #[test]
    fn an_id_becomes_the_object_path_the_desktop_expects() {
        assert_eq!(object_path("os.nodalix.Notes"), "/os/nodalix/Notes");
        assert_eq!(object_path("a.b-c"), "/a/b_c");
    }

    #[test]
    fn a_page_asked_for_by_action_is_passed_on() {
        let call = (
            "open-page",
            vec!["wifi".to_variant()],
            VariantDict::new(None),
        )
            .to_variant();
        assert_eq!(
            open_page(&call).as_deref(),
            Some("nodalix-action:open-page:wifi")
        );
        let other = ("quit", Vec::<glib::Variant>::new(), VariantDict::new(None)).to_variant();
        assert_eq!(open_page(&other), None);
    }

    #[test]
    fn arguments_are_made_absolute() {
        let here = std::env::current_dir().expect("a working directory");
        assert_eq!(absolute("note.md"), here.join("note.md").to_string_lossy());
        assert_eq!(absolute("file:///tmp/a%20b.md"), "/tmp/a b.md");
        assert_eq!(absolute("geo:1,2"), "geo:1,2");
    }
}
