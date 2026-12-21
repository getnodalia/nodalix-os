//! Asking the desktop for the picture, through the screenshot portal
//! (`org.freedesktop.portal.Screenshot`). The portal is what knows how to take a picture on the
//! running compositor, so this works the same on Wayland and X11, and in a sandbox.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use capturas_core::Mode;
use nodalia_gtk::gtk::{
    gio::{self, prelude::*},
    glib,
};

pub enum Outcome {
    Taken(PathBuf),
    /// The person closed the desktop's picker.
    Cancelled,
    Failed(String),
}

const BUS_NAME: &str = "org.freedesktop.portal.Desktop";
const OBJECT: &str = "/org/freedesktop/portal/desktop";

type Done = Rc<RefCell<Option<Box<dyn FnOnce(Outcome)>>>>;

/// Takes the picture and calls `done` with what came of it, once.
pub fn capture(mode: Mode, done: impl FnOnce(Outcome) + 'static) {
    let done: Done = Rc::new(RefCell::new(Some(Box::new(done))));
    let finish = {
        let done = done.clone();
        move |outcome: Outcome| {
            let callback = done.borrow_mut().take();
            if let Some(callback) = callback {
                callback(outcome);
            }
        }
    };
    gio::bus_get(
        gio::BusType::Session,
        gio::Cancellable::NONE,
        move |connection| {
            let connection = match connection {
                Ok(c) => c,
                Err(e) => return finish(Outcome::Failed(e.message().to_string())),
            };
            request(&connection, mode, finish);
        },
    );
}

fn request(connection: &gio::DBusConnection, mode: Mode, finish: impl Fn(Outcome) + 'static) {
    let finish = Rc::new(finish);
    // The portal answers on a request object whose name we can work out beforehand, so that the
    // answer cannot arrive before we are listening.
    let sender = connection
        .unique_name()
        .map(|n| n.trim_start_matches(':').replace('.', "_"))
        .unwrap_or_default();
    let token = format!("nodalix{}", glib::random_int());
    let path = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");

    let subscription: Rc<RefCell<Option<gio::SignalSubscription>>> = Rc::new(RefCell::new(None));
    let held = subscription.clone();
    let on_response = finish.clone();
    let id = connection.subscribe_to_signal(
        Some(BUS_NAME),
        Some("org.freedesktop.portal.Request"),
        Some("Response"),
        Some(&path),
        None,
        gio::DBusSignalFlags::NONE,
        move |signal| {
            // One answer only.
            held.borrow_mut().take();
            let answer = signal
                .parameters
                .get::<(u32, HashMap<String, glib::Variant>)>();
            match answer {
                Some((0, results)) => {
                    let uri = results.get("uri").and_then(|v| v.get::<String>());
                    match uri.and_then(|u| gio::File::for_uri(&u).path()) {
                        Some(path) => on_response(Outcome::Taken(path)),
                        None => on_response(Outcome::Failed(String::new())),
                    }
                }
                Some((1, _)) => on_response(Outcome::Cancelled),
                _ => on_response(Outcome::Failed(String::new())),
            }
        },
    );
    *subscription.borrow_mut() = Some(id);

    let options = glib::VariantDict::new(None);
    options.insert("handle_token", token.as_str());
    options.insert("interactive", mode == Mode::Interactive);
    options.insert("modal", true);
    let parameters = glib::Variant::tuple_from_iter(["".to_variant(), options.end()]);
    let failed = finish.clone();
    connection.call(
        Some(BUS_NAME),
        OBJECT,
        "org.freedesktop.portal.Screenshot",
        "Screenshot",
        Some(&parameters),
        None,
        gio::DBusCallFlags::NONE,
        -1,
        gio::Cancellable::NONE,
        move |reply| {
            if let Err(e) = reply {
                subscription.borrow_mut().take();
                failed(Outcome::Failed(e.message().to_string()));
            }
        },
    );
}

/// Shows `path` selected in the file manager (Archivador answers `FileManager1`); if there is
/// none, opens the folder.
pub fn show_in_folder(path: &std::path::Path) {
    let uri = gio::File::for_path(path).uri().to_string();
    let folder = path
        .parent()
        .map(|p| gio::File::for_path(p).uri().to_string());
    gio::bus_get(
        gio::BusType::Session,
        gio::Cancellable::NONE,
        move |connection| {
            let Ok(connection) = connection else {
                return;
            };
            let parameters = (vec![uri], "").to_variant();
            connection.call(
                Some("org.freedesktop.FileManager1"),
                "/org/freedesktop/FileManager1",
                "org.freedesktop.FileManager1",
                "ShowItems",
                Some(&parameters),
                None,
                gio::DBusCallFlags::NONE,
                -1,
                gio::Cancellable::NONE,
                move |reply| {
                    if reply.is_err() {
                        if let Some(folder) = folder {
                            let _ = gio::AppInfo::launch_default_for_uri(
                                &folder,
                                gio::AppLaunchContext::NONE,
                            );
                        }
                    }
                },
            );
        },
    );
}
