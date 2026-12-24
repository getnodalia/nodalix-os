//! Archivador, the Nodalix file manager.

mod browser;
mod columns;
mod customize;
mod dialogs;
mod external;
mod fileicons;
mod folders;
mod i18n;
mod icons;
mod items;
mod object;
mod open_with;
mod picker;
mod portal;
mod properties;
mod share;
mod sheet;
mod shortcuts;
mod thumbnailers;
mod thumbs;
mod transfer;
mod window;

use std::path::PathBuf;

use ndl::gtk::{self, gio, glib, prelude::*};
use nodalia_gtk as ndl;

use crate::window::Window;

const APP_ID: &str = "os.nodalix.Archivador";
const STYLE: &str = include_str!("style.css");

/// Keyboard shortcuts, by action.
const ACCELS: &[(&str, &[&str])] = &[
    ("win.back", &["<Alt>Left", "BackSpace"]),
    ("win.forward", &["<Alt>Right"]),
    ("win.up", &["<Alt>Up"]),
    ("win.home", &["<Alt>Home"]),
    ("win.refresh", &["F5", "<Ctrl>r"]),
    ("win.new-folder", &["<Ctrl><Shift>n"]),
    ("win.copy", &["<Ctrl>c"]),
    ("win.cut", &["<Ctrl>x"]),
    ("win.copy-path", &["<Ctrl><Shift>c"]),
    ("win.paste", &["<Ctrl>v"]),
    ("win.select-all", &["<Ctrl>a"]),
    ("win.rename", &["F2"]),
    ("win.duplicate", &["<Ctrl>d"]),
    ("win.trash", &["Delete"]),
    ("win.delete", &["<Shift>Delete"]),
    ("win.open", &["<Ctrl>o"]),
    ("win.open-in-tab", &["<Ctrl>Return"]),
    ("tabs.new", &["<Ctrl>t"]),
    ("tabs.next", &["<Ctrl>Tab", "<Ctrl>Page_Down"]),
    ("tabs.previous", &["<Ctrl><Shift>Tab", "<Ctrl>Page_Up"]),
    ("tabs.split", &["F3"]),
    ("win.properties", &["<Alt>Return"]),
    ("win.search", &["<Ctrl>f"]),
    ("win.location", &["<Ctrl>l"]),
    ("win.show-hidden", &["<Ctrl>h"]),
    ("win.view::list", &["<Ctrl>1"]),
    ("win.view::grid", &["<Ctrl>2"]),
    ("win.view::columns", &["<Ctrl>3"]),
    ("win.close", &["<Ctrl>w"]),
    ("win.preferences", &["<Ctrl>comma"]),
    ("win.shortcuts", &["<Ctrl>question"]),
];

/// What every window of this binary needs: the look, the drag threshold and the shortcuts.
pub fn set_up(app: &gtk::Application) {
    nodalix_ui::init(STYLE);
    // A drag should start as soon as the pointer means it, not after a long pull.
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_dnd_drag_threshold(4);
    }
    for (action, keys) in ACCELS {
        app.set_accels_for_action(action, keys);
    }
}

fn main() -> glib::ExitCode {
    // The file chooser the desktop asks for, started by D-Bus: see `portal`.
    if std::env::args_os().nth(1).is_some_and(|a| a == "--portal") {
        return portal::run();
    }
    let app = gtk::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_OPEN | gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    // Started by D-Bus for a call, or left without windows, Archivador waits a little before it
    // quits, so the next "show in folder" does not have to start it again.
    app.set_inactivity_timeout(10_000);
    app.connect_startup(|app| {
        set_up(app);
        external::serve(app);
    });
    app.connect_activate(|app| {
        if let Some(window) = app.active_window() {
            window.present();
        } else {
            Window::new(app, home()).present();
        }
    });
    // `nodalix-archivador /some/folder`, `--select file`, `--new-window`, `--quit`: the
    // command line Nautilus took.
    app.connect_command_line(external::command_line);
    // Opened through D-Bus activation of the app itself (a launcher with files): folders open,
    // a file opens its folder with the file selected.
    app.connect_open(|app, files, _| {
        for file in files {
            let Some(path) = file.path() else { continue };
            if path.is_dir() {
                Window::new(app, path).present();
            } else if let Some(parent) = path.parent() {
                let window = Window::new(app, parent.to_path_buf());
                window.select_after_load(vec![path]);
                window.present();
            }
        }
    });
    app.run()
}

pub fn home() -> PathBuf {
    glib::home_dir()
}

/// Whether `path` is on another machine (the cloud, a network share, SSH, GVfs): looking at a
/// file there takes as long as the network does. The mount table is read again after a few
/// seconds, so a drive that was just connected is noticed and the list is not read for every file.
pub fn is_remote(path: &std::path::Path) -> bool {
    use std::cell::RefCell;
    use std::time::{Duration, Instant};
    thread_local! {
        static MOUNTS: RefCell<Option<(Instant, Vec<PathBuf>)>> = const { RefCell::new(None) };
    }
    let mounts = MOUNTS.with(|cache| {
        let mut cache = cache.borrow_mut();
        match &*cache {
            Some((read, mounts)) if read.elapsed() < Duration::from_secs(5) => mounts.clone(),
            _ => {
                let mounts = std::fs::read_to_string("/proc/self/mountinfo")
                    .map(|info| archivador_core::cloud::remote_mounts(&info))
                    .unwrap_or_default();
                *cache = Some((Instant::now(), mounts.clone()));
                mounts
            }
        }
    });
    archivador_core::cloud::is_remote(
        &mounts,
        &home(),
        &glib::user_runtime_dir().join("gvfs"),
        path,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One test for what needs GTK: it can only be started from one thread.
    #[test]
    fn shortcuts_parse_and_leave_text_boxes_their_keys() {
        // Without a display (CI) there is nothing to parse with.
        if gtk::init().is_err() {
            return;
        }
        for (action, keys) in ACCELS {
            for key in *keys {
                assert!(
                    gtk::accelerator_parse(*key).is_some(),
                    "{key} for {action} does not parse"
                );
            }
        }

        // Delete in the path bar, the search or a name must edit the text, not trash files.
        let window = gtk::Window::new();
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let entry = gtk::Entry::new();
        let button = gtk::Button::new();
        column.append(&entry);
        column.append(&button);
        window.set_child(Some(&column));
        let actions = gio::SimpleActionGroup::new();
        actions.add_action(&gio::SimpleAction::new("trash", None));
        window.insert_action_group("win", Some(&actions));
        window::keep_keys_for_text(&window, move || Some(actions.clone()));
        window.present();
        let trash = || gtk::prelude::WidgetExt::activate_action(&window, "win.trash", None);
        entry.grab_focus();
        assert!(trash().is_err(), "a text box must keep its keys");
        button.grab_focus();
        assert!(trash().is_ok(), "the files get their shortcuts back");
        window.destroy();
    }
}
