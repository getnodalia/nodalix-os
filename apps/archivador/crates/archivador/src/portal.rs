//! Archivador as the desktop's file chooser: the backend of
//! `org.freedesktop.portal.FileChooser`, through which GTK, Qt, Electron, browsers and sandboxed
//! apps ask the user to open or save a file.
//!
//! It runs as `nodalix-archivador --portal`, a process of its own that D-Bus starts, so the
//! chooser does not depend on a window of files being open, or take it down with it. It answers on
//! two names:
//!
//! - `org.freedesktop.impl.portal.desktop.nodalix`, the backend that Nodalix's
//!   `gnome-portals.conf` picks;
//! - `org.gnome.Nautilus`, which `xdg-desktop-portal-gnome` hands its file choosers to since
//!   GNOME 47. Archivador takes Nautilus's place, so without this name every program on a GNOME
//!   desktop that uses that backend gets no chooser at all.

use std::cell::RefCell;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::rc::Rc;

use archivador_core::chooser::{Filter, Rule};
use ndl::gtk::{self, gio, glib, prelude::*};
use nodalia_gtk as ndl;

use crate::picker::{self, Answer, Choice, Kind, Picker, Question};

const APP_ID: &str = "os.nodalix.Archivador.Portal";
const BUS_NAMES: [&str; 2] = [
    "org.freedesktop.impl.portal.desktop.nodalix",
    "org.gnome.Nautilus",
];
const OBJECT_PATH: &str = "/org/freedesktop/portal/desktop";
const CHOOSER: &str = "org.freedesktop.impl.portal.FileChooser";
const REQUEST: &str = "org.freedesktop.impl.portal.Request";

/// How long the backend stays after its last dialog, for the next one to open at once.
const LINGER_MS: u32 = 120_000;

const INTERFACES: &str = r#"<node>
  <interface name="org.freedesktop.impl.portal.FileChooser">
    <method name="OpenFile">
      <arg type="o" name="handle" direction="in"/>
      <arg type="s" name="app_id" direction="in"/>
      <arg type="s" name="parent_window" direction="in"/>
      <arg type="s" name="title" direction="in"/>
      <arg type="a{sv}" name="options" direction="in"/>
      <arg type="u" name="response" direction="out"/>
      <arg type="a{sv}" name="results" direction="out"/>
    </method>
    <method name="SaveFile">
      <arg type="o" name="handle" direction="in"/>
      <arg type="s" name="app_id" direction="in"/>
      <arg type="s" name="parent_window" direction="in"/>
      <arg type="s" name="title" direction="in"/>
      <arg type="a{sv}" name="options" direction="in"/>
      <arg type="u" name="response" direction="out"/>
      <arg type="a{sv}" name="results" direction="out"/>
    </method>
    <method name="SaveFiles">
      <arg type="o" name="handle" direction="in"/>
      <arg type="s" name="app_id" direction="in"/>
      <arg type="s" name="parent_window" direction="in"/>
      <arg type="s" name="title" direction="in"/>
      <arg type="a{sv}" name="options" direction="in"/>
      <arg type="u" name="response" direction="out"/>
      <arg type="a{sv}" name="results" direction="out"/>
    </method>
  </interface>
  <interface name="org.freedesktop.impl.portal.Request">
    <method name="Close"/>
  </interface>
</node>"#;

/// Runs the backend until it has been idle for a while.
pub fn run() -> glib::ExitCode {
    // A portal backend must not ask the portal for anything while it starts: the portal waits
    // for the backend, and both would sit until a timeout. GTK reads this when it starts, and
    // the variable is put back so that what the chooser launches is not affected.
    let before = std::env::var_os("GDK_DEBUG");
    std::env::set_var("GDK_DEBUG", "no-portals");
    let started = gtk::init();
    match before {
        Some(value) => std::env::set_var("GDK_DEBUG", value),
        None => std::env::remove_var("GDK_DEBUG"),
    }
    if let Err(error) = started {
        eprintln!("nodalix-archivador: no display for the file chooser: {error}");
        return glib::ExitCode::FAILURE;
    }

    let app = gtk::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::IS_SERVICE)
        .build();
    app.set_inactivity_timeout(LINGER_MS);
    app.connect_startup(|app| {
        crate::set_up(app);
        serve(app);
    });
    // A service is never activated to show a window of its own.
    app.connect_activate(|_| {});
    app.run_with_args::<&str>(&[])
}

fn serve(app: &gtk::Application) {
    let Some(connection) = app.dbus_connection() else {
        return;
    };
    let Ok(node) = gio::DBusNodeInfo::for_xml(INTERFACES) else {
        return;
    };
    let (Some(chooser), Some(request)) = (
        node.lookup_interface(CHOOSER),
        node.lookup_interface(REQUEST),
    ) else {
        return;
    };
    let weak = app.downgrade();
    let registered = connection
        .register_object(OBJECT_PATH, &chooser)
        .method_call(move |connection, _, _, _, method, params, invocation| {
            let Some(app) = weak.upgrade() else {
                invocation.return_dbus_error("org.freedesktop.DBus.Error.Failed", "Quitting");
                return;
            };
            match read(method, &params) {
                Some((handle, question)) => {
                    ask(&app, &connection, &request, handle, question, invocation);
                }
                None => invocation.return_dbus_error(
                    "org.freedesktop.DBus.Error.InvalidArgs",
                    "Not a file chooser request",
                ),
            }
        })
        .build();
    if let Err(error) = registered {
        glib::g_warning!("archivador", "Can't offer {CHOOSER}: {error}");
        return;
    }
    for name in BUS_NAMES {
        // Dropping the id does not give the name up.
        let _owner = gio::bus_own_name_on_connection(
            &connection,
            name,
            gio::BusNameOwnerFlags::NONE,
            |_, _| {},
            |_, name| glib::g_message!("archivador", "{name} is held by another program"),
        );
    }
}

/// Shows the dialog for one call and answers it when the user is done, or when the program that
/// asked takes the question back.
fn ask(
    app: &gtk::Application,
    connection: &gio::DBusConnection,
    request: &gio::DBusInterfaceInfo,
    handle: String,
    question: Question,
    invocation: gio::DBusMethodInvocation,
) {
    // Held until the answer is sent: a dialog the user is looking at keeps the backend running.
    let hold = app.hold();
    let filters = question.filters.clone();
    let registration: Rc<RefCell<Option<gio::RegistrationId>>> = Rc::default();
    let done = {
        let connection = connection.clone();
        let registration = registration.clone();
        move |answer: Answer| {
            if let Some(id) = registration.borrow_mut().take() {
                let _ = connection.unregister_object(id);
            }
            invocation.return_value(Some(&reply(answer, &filters)));
            drop(hold);
        }
    };
    let picker = picker::present(app, question, done);

    let picker: Rc<Picker> = picker;
    let weak = Rc::downgrade(&picker);
    let exported = connection
        .register_object(&handle, request)
        .method_call(move |_, _, _, _, _, _, invocation| {
            invocation.return_value(None);
            if let Some(picker) = weak.upgrade() {
                picker.end();
            }
        })
        .build();
    match exported {
        Ok(id) => *registration.borrow_mut() = Some(id),
        Err(error) => glib::g_message!("archivador", "Can't export {handle}: {error}"),
    }
}

/// The arguments of `OpenFile`, `SaveFile` and `SaveFiles`: where to put the request object, and
/// what is asked.
fn read(method: &str, params: &glib::Variant) -> Option<(String, Question)> {
    if params.n_children() != 5 {
        return None;
    }
    let handle = params.child_value(0).str()?.to_owned();
    glib::variant::ObjectPath::try_from(handle.clone()).ok()?;
    let app_id = params.child_value(1).str()?.to_owned();
    let parent = params.child_value(2).str()?.to_owned();
    let title = params.child_value(3).str()?.to_owned();
    let options = glib::VariantDict::new(Some(&params.child_value(4)));

    let flag = |key: &str| options.lookup::<bool>(key).ok().flatten();
    let text = |key: &str| options.lookup::<String>(key).ok().flatten();
    let path = |key: &str| {
        options
            .lookup::<Vec<u8>>(key)
            .ok()
            .flatten()
            .and_then(|bytes| path_of(&bytes))
    };

    let current_file = path("current_file");
    let kind = match method {
        "OpenFile" => Kind::Open {
            multiple: flag("multiple").unwrap_or(false),
            directory: flag("directory").unwrap_or(false),
        },
        "SaveFile" => Kind::Save {
            name: text("current_name")
                .or_else(|| {
                    current_file
                        .as_ref()
                        .and_then(|f| f.file_name())
                        .map(|n| n.to_string_lossy().into_owned())
                })
                .unwrap_or_default(),
        },
        "SaveFiles" => Kind::SaveFiles {
            names: options
                .lookup::<Vec<Vec<u8>>>("files")
                .ok()
                .flatten()
                .unwrap_or_default()
                .iter()
                .filter_map(|bytes| path_of(bytes))
                .map(|p| p.to_string_lossy().into_owned())
                .collect(),
        },
        _ => return None,
    };

    type RawFilter = (String, Vec<(u32, String)>);
    let filter = |(name, rules): RawFilter| Filter {
        name,
        rules: rules
            .into_iter()
            .filter_map(|(kind, value)| match kind {
                0 => Some(Rule::Glob(value)),
                1 => Some(Rule::Mime(value)),
                _ => None,
            })
            .collect(),
    };
    let mut filters: Vec<Filter> = options
        .lookup::<Vec<RawFilter>>("filters")
        .ok()
        .flatten()
        .unwrap_or_default()
        .into_iter()
        .map(filter)
        .collect();
    let current_filter = options
        .lookup::<RawFilter>("current_filter")
        .ok()
        .flatten()
        .map(filter)
        .map(|current| {
            filters
                .iter()
                .position(|f| *f == current)
                .unwrap_or_else(|| {
                    filters.insert(0, current);
                    0
                })
        });

    type RawChoice = (String, String, Vec<(String, String)>, String);
    let choices = options
        .lookup::<Vec<RawChoice>>("choices")
        .ok()
        .flatten()
        .unwrap_or_default()
        .into_iter()
        .map(|(id, label, options, initial)| Choice {
            id,
            label,
            options,
            initial,
        })
        .collect();

    let folder = current_file
        .as_ref()
        .and_then(|f| f.parent().map(PathBuf::from))
        .filter(|_| method == "SaveFile")
        .or_else(|| path("current_folder"));

    Some((
        handle,
        Question {
            app_id,
            parent,
            title,
            kind,
            accept_label: text("accept_label"),
            modal: flag("modal").unwrap_or(true),
            filters,
            current_filter,
            choices,
            folder,
        },
    ))
}

/// A path as the portal sends it: bytes with a NUL at the end.
fn path_of(bytes: &[u8]) -> Option<PathBuf> {
    let bytes = bytes.split(|&b| b == 0).next().unwrap_or_default();
    (!bytes.is_empty()).then(|| PathBuf::from(OsStr::from_bytes(bytes)))
}

/// `(response, results)`: 0 with what was chosen, 1 when the user said no, 2 when the question
/// was taken back.
fn reply(answer: Answer, filters: &[Filter]) -> glib::Variant {
    let results = glib::VariantDict::new(None);
    let response: u32 = match answer {
        Answer::Chosen {
            paths,
            choices,
            filter,
        } => {
            let uris: Vec<String> = paths
                .iter()
                .map(|p| gio::File::for_path(p).uri().to_string())
                .collect();
            results.insert("uris", uris);
            results.insert("choices", choices);
            if let Some(filter) = filter.and_then(|i| filters.get(i)) {
                let rules: Vec<(u32, String)> = filter
                    .rules
                    .iter()
                    .map(|rule| match rule {
                        Rule::Glob(pattern) => (0, pattern.clone()),
                        Rule::Mime(mime) => (1, mime.clone()),
                    })
                    .collect();
                results.insert("current_filter", (filter.name.clone(), rules));
            }
            results.insert("writable", true);
            0
        }
        Answer::Cancelled => 1,
        Answer::Ended => 2,
    };
    glib::Variant::tuple_from_iter([response.to_variant(), results.end()])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(options: glib::Variant) -> glib::Variant {
        glib::Variant::tuple_from_iter([
            glib::variant::ObjectPath::try_from("/org/freedesktop/portal/desktop/request/1_1/t")
                .unwrap()
                .to_variant(),
            "org.example.App".to_variant(),
            "wayland:abc".to_variant(),
            "Open".to_variant(),
            options,
        ])
    }

    #[test]
    fn an_open_request_is_read_with_its_filters_and_folder() {
        let options = glib::VariantDict::new(None);
        options.insert("multiple", true);
        options.insert("current_folder", b"/home/u/Pictures\0".to_vec());
        options.insert(
            "filters",
            vec![("Text".to_owned(), vec![(0u32, "*.txt".to_owned())])],
        );
        options.insert(
            "current_filter",
            ("Images".to_owned(), vec![(1u32, "image/*".to_owned())]),
        );
        let (handle, question) = read("OpenFile", &call(options.end())).unwrap();
        assert!(handle.ends_with("/t"));
        assert!(matches!(
            question.kind,
            Kind::Open {
                multiple: true,
                directory: false
            }
        ));
        assert_eq!(question.folder, Some(PathBuf::from("/home/u/Pictures")));
        // A filter asked for that is not in the list joins it, and is the one in use.
        assert_eq!(question.filters.len(), 2);
        assert_eq!(question.current_filter, Some(0));
        assert_eq!(question.filters[0].rules, [Rule::Mime("image/*".into())]);
        assert!(question.modal);
    }

    #[test]
    fn saving_an_existing_file_starts_where_it_is_with_its_name() {
        let options = glib::VariantDict::new(None);
        options.insert("current_file", b"/tmp/x/report.odt\0".to_vec());
        let (_, question) = read("SaveFile", &call(options.end())).unwrap();
        assert!(matches!(question.kind, Kind::Save { ref name } if name == "report.odt"));
        assert_eq!(question.folder, Some(PathBuf::from("/tmp/x")));
    }

    #[test]
    fn a_reply_carries_file_uris() {
        let reply = reply(
            Answer::Chosen {
                paths: vec![PathBuf::from("/tmp/a b#.txt")],
                choices: vec![("encoding".into(), "utf8".into())],
                filter: None,
            },
            &[],
        );
        assert_eq!(reply.type_().as_str(), "(ua{sv})");
        assert_eq!(reply.child_value(0).get::<u32>(), Some(0));
        let results = glib::VariantDict::new(Some(&reply.child_value(1)));
        assert_eq!(
            results.lookup::<Vec<String>>("uris").unwrap(),
            Some(vec!["file:///tmp/a%20b%23.txt".to_owned()])
        );
    }

    #[test]
    fn the_interfaces_parse() {
        let node = gio::DBusNodeInfo::for_xml(INTERFACES).unwrap();
        assert!(node.lookup_interface(CHOOSER).is_some());
        assert!(node.lookup_interface(REQUEST).is_some());
    }
}
