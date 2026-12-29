// SPDX-License-Identifier: GPL-3.0-or-later
//! What other programs ask of Archivador: the command line Nautilus took (folders, URIs,
//! `--select`), and the freedesktop.org `org.freedesktop.FileManager1` interface on the session
//! bus, through which browsers, chat apps, Steam and the OpenURI portal "show in folder". D-Bus
//! starts `nodalix-archivador --gapplication-service` for it, which has no window of its own.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use archivador_core::launch::{self, Target};

use crate::app::Launch;
use crate::choose::bytes;
use crate::service::{own_name, window_arguments, Stay};
use crate::system;

pub const BUS_NAME: &str = "org.freedesktop.FileManager1";
const OBJECT_PATH: &str = "/org/freedesktop/FileManager1";
/// Archivador's own method on the same object, for `--quit`.
const OWN: &str = "os.nodalix.Archivador.Service";
const INTERFACE: &str = r#"<node>
  <interface name="org.freedesktop.FileManager1">
    <method name="ShowFolders">
      <arg type="as" name="URIs" direction="in"/>
      <arg type="s" name="StartupId" direction="in"/>
    </method>
    <method name="ShowItems">
      <arg type="as" name="URIs" direction="in"/>
      <arg type="s" name="StartupId" direction="in"/>
    </method>
    <method name="ShowItemProperties">
      <arg type="as" name="URIs" direction="in"/>
      <arg type="s" name="StartupId" direction="in"/>
    </method>
  </interface>
  <interface name="os.nodalix.Archivador.Service">
    <method name="Quit"/>
  </interface>
</node>"#;

/// How long the service stays after its last window, so the next "show in folder" is quick.
const LINGER: u32 = 10;

/// With `NODALIX_ARCHIVADOR_TRACE` set to a file, each window opened for another program is
/// written down there, one line each: what the tests read back.
fn trace(what: &str, folder: &Path, selected: &[PathBuf]) {
    let Some(file) = std::env::var_os("NODALIX_ARCHIVADOR_TRACE") else {
        return;
    };
    let selected: Vec<String> = selected
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let line = format!(
        "{what}\t{}\t{}\n",
        folder.to_string_lossy(),
        selected.join("\t")
    );
    if let Ok(mut out) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
    {
        let _ = out.write_all(line.as_bytes());
    }
}

fn place(target: Target) -> PathBuf {
    match target {
        Target::Path(path) => path,
        Target::Trash => PathBuf::from(system::TRASH),
        Target::Recent => PathBuf::from(system::RECENT),
    }
}

/// A window on `folder`, with `selected` selected in it.
fn window(folder: PathBuf, selected: &[PathBuf]) -> Launch {
    trace("show", &folder, selected);
    Launch {
        folder: Some(bytes(&folder)),
        select: selected.iter().map(|p| bytes(p)).collect(),
        ..Launch::default()
    }
}

/// The window of the folder of each item, the items selected in it.
fn items(items: &[PathBuf]) -> Vec<Launch> {
    launch::by_folder(items)
        .into_iter()
        .map(|(folder, selected)| window(folder, &selected))
        .collect()
}

/// The windows of a command line: each folder, and a file in the folder that holds it.
pub fn locations(targets: Vec<Target>, selected: Vec<PathBuf>) -> Vec<Launch> {
    let mut windows = Vec::new();
    let mut files = Vec::new();
    for target in targets {
        match target {
            Target::Path(path) if !path.is_dir() => files.push(path),
            other => windows.push(window(place(other), &[])),
        }
    }
    windows.extend(items(&files));
    windows.extend(items(&selected));
    windows
}

/// The windows one call of `org.freedesktop.FileManager1` asks for.
fn call(method: &str, uris: &[String]) -> Result<Vec<Launch>, String> {
    let root = Path::new("/");
    let targets: Vec<Target> = uris
        .iter()
        .filter_map(|u| launch::target(u, root))
        .collect();
    if targets.is_empty() && !uris.is_empty() {
        return Err(format!("None of these can be shown: {}", uris.join(", ")));
    }
    let paths = |targets: Vec<Target>| {
        let mut paths = Vec::new();
        let mut places = Vec::new();
        for target in targets {
            match target {
                Target::Path(path) => paths.push(path),
                other => places.push(other),
            }
        }
        (paths, places)
    };
    Ok(match method {
        "ShowFolders" => targets.into_iter().map(|t| window(place(t), &[])).collect(),
        "ShowItems" => {
            let (paths, places) = paths(targets);
            // The trash and Recent are not in a folder: they are shown themselves.
            let mut windows: Vec<Launch> =
                places.into_iter().map(|t| window(place(t), &[])).collect();
            windows.extend(items(&paths));
            windows
        }
        "ShowItemProperties" => {
            let (paths, _) = paths(targets);
            launch::by_folder(&paths)
                .into_iter()
                .map(|(folder, selected)| {
                    trace("properties", &folder, &selected);
                    Launch {
                        properties: true,
                        ..window(folder, &selected)
                    }
                })
                .collect()
        }
        other => return Err(format!("No method {other}")),
    })
}

/// Starts a window in its own process, keeping the service while it is open.
fn open(launch: &Launch, startup_id: &str, stay: &Stay) {
    let Some(arguments) = window_arguments(launch) else {
        return;
    };
    let launcher = gio::SubprocessLauncher::new(gio::SubprocessFlags::NONE);
    if !startup_id.is_empty() {
        // So that the desktop gives the new window the focus of the program that asked.
        launcher.setenv("XDG_ACTIVATION_TOKEN", startup_id, true);
        launcher.setenv("DESKTOP_STARTUP_ID", startup_id, true);
    }
    let arguments: Vec<&std::ffi::OsStr> = arguments.iter().map(|a| a.as_os_str()).collect();
    match launcher.spawn(&arguments) {
        Ok(child) => stay.watch(child),
        Err(error) => eprintln!("archivador: {error}"),
    }
}

/// Asks the service that is running, if it is Archivador's, to close its windows and leave.
pub fn quit() {
    let Ok(connection) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else {
        return;
    };
    // Another file manager holding the name does not know the method: nothing happens to it.
    let _ = connection.call_sync(
        Some(BUS_NAME),
        OBJECT_PATH,
        OWN,
        "Quit",
        None,
        None,
        gio::DBusCallFlags::NO_AUTO_START,
        2000,
        gio::Cancellable::NONE,
    );
}

/// Puts `org.freedesktop.FileManager1` on the session bus and serves it until idle.
pub fn run() -> ExitCode {
    let main = glib::MainLoop::new(None, false);
    let stay = Stay::new(main.clone(), LINGER);
    let connection = match gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) {
        Ok(connection) => connection,
        Err(error) => {
            eprintln!("archivador: {error}");
            return ExitCode::FAILURE;
        }
    };
    let Ok(node) = gio::DBusNodeInfo::for_xml(INTERFACE) else {
        return ExitCode::FAILURE;
    };
    let (Some(info), Some(own)) = (node.lookup_interface(BUS_NAME), node.lookup_interface(OWN))
    else {
        return ExitCode::FAILURE;
    };
    let quit = stay.clone();
    let registered = connection
        .register_object(OBJECT_PATH, &own)
        .method_call(move |_, _, _, _, _, _, invocation| {
            invocation.return_value(None);
            quit.quit();
        })
        .build();
    if let Err(error) = registered {
        eprintln!("archivador: can't offer {OWN}: {error}");
    }
    // The object is there before the name is asked for, so a call that comes the moment the name
    // is ours finds it.
    let registered = connection
        .register_object(OBJECT_PATH, &info)
        .method_call(move |_, _, _, _, method, params, invocation| {
            let Some((uris, startup_id)) = params.get::<(Vec<String>, String)>() else {
                invocation
                    .return_dbus_error("org.freedesktop.DBus.Error.InvalidArgs", "Expected (as s)");
                return;
            };
            match call(method, &uris) {
                Ok(windows) => {
                    for launch in &windows {
                        open(launch, &startup_id, &stay);
                    }
                    invocation.return_value(None);
                }
                Err(message) => {
                    invocation.return_dbus_error("org.freedesktop.DBus.Error.InvalidArgs", &message)
                }
            }
        })
        .build();
    if let Err(error) = registered {
        eprintln!("archivador: can't offer {BUS_NAME}: {error}");
        return ExitCode::FAILURE;
    }
    // If another file manager has it, Archivador waits in line and takes it when that one lets go.
    own_name(BUS_NAME, gio::BusNameOwnerFlags::ALLOW_REPLACEMENT);
    main.run();
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_open_their_folders_and_properties_are_asked_for() {
        let uris = vec![
            "file:///tmp/a/one".to_owned(),
            "file:///tmp/a/two".to_owned(),
            "trash:///".to_owned(),
        ];
        let windows = call("ShowItems", &uris).expect("windows");
        assert_eq!(windows.len(), 2);
        assert_eq!(windows[1].folder, Some(b"/tmp/a".to_vec()));
        assert_eq!(windows[1].select.len(), 2);
        let windows = call("ShowItemProperties", &uris).expect("windows");
        assert_eq!(windows.len(), 1);
        assert!(windows[0].properties);
        assert!(call("ShowFolders", &["not://here".to_owned()]).is_err());
        assert!(gio::DBusNodeInfo::for_xml(INTERFACE).is_ok());
    }
}
