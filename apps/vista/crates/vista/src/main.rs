//! Nodalix Vista: the viewer for photos, PDFs, video, audio and text, and the window Archivador
//! opens with the space bar.

mod card;
mod fsutil;
mod i18n;
mod image;
mod info_panel;
mod markup;
mod media;
mod pdf;
mod pdf_find;
mod pdf_pages;
mod pdf_select;
mod photo;
mod prefs;
mod print;
mod sharp;
mod text;
mod thumbs;
mod trim_bar;
mod turns;
mod window;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use archivador_core::launch::{target, Target};
use ndl::gtk::{self, gio, glib, prelude::*};
use nodalia_gtk as ndl;

use crate::window::VistaWindow;

const APP_ID: &str = "os.nodalix.Vista";
const STYLE: &str = include_str!("style.css");
/// The app's own icon (`os.nodalix.Vista`) comes with the icon theme; until it does, the theme's
/// generic image viewer icon stands in.
const ICON: &str = "os.nodalix.Vista";

fn main() -> glib::ExitCode {
    let app = gtk::Application::builder()
        .application_id(APP_ID)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    app.connect_startup(|app| {
        nodalix_ui::init(STYLE);
        nodalix_ui::closing_keys(app);
    });
    // The one window. Held here, not in a thread-local, so that it is let go of while GTK is
    // still running.
    let slot: Rc<RefCell<Option<Rc<VistaWindow>>>> = Rc::new(RefCell::new(None));
    app.connect_command_line(move |app, line| {
        let cwd = line.cwd().unwrap_or_else(|| PathBuf::from("/"));
        let paths: Vec<PathBuf> = line
            .arguments()
            .iter()
            .skip(1)
            // `--` ends the options; it is not a file.
            .filter(|a| a.as_encoded_bytes() != b"--")
            .filter_map(|a| target(&a.to_string_lossy(), &cwd))
            .filter_map(|t| match t {
                Target::Path(p) => Some(p),
                _ => None,
            })
            .collect();
        let existing = slot.borrow().clone();
        let window = existing.unwrap_or_else(|| {
            let window = VistaWindow::new(app);
            let held = Rc::downgrade(&slot);
            window.window.connect_close_request(move |_| {
                if let Some(held) = held.upgrade() {
                    held.borrow_mut().take();
                }
                glib::Propagation::Proceed
            });
            *slot.borrow_mut() = Some(window.clone());
            window
        });
        if !paths.is_empty() {
            window.open_paths(&paths);
        }
        window.window.present();
        0.into()
    });
    app.run()
}
