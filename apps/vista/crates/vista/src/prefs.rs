//! The shortcut list and the About window.

use ndl::gtk::{self, prelude::*};
use nodalia_gtk as ndl;

use crate::i18n::tr;
use crate::ICON;

pub fn shortcuts(parent: &impl IsA<gtk::Widget>) {
    let dialog = ndl::ShortcutsDialog::new();
    dialog.set_title(tr("Keyboard shortcuts"));
    let section = |title: &'static str, items: &[(&'static str, &str)]| {
        let section = ndl::ShortcutsSection::new(Some(tr(title)));
        for (name, accel) in items {
            section.add(ndl::ShortcutsItem::new(tr(name), accel));
        }
        section
    };
    dialog.add(section(
        "Navigation",
        &[
            ("Previous", "Left"),
            ("Next", "Right"),
            ("Open", "Return"),
            ("Open file…", "<Control>o"),
            ("Close", "space"),
        ],
    ));
    dialog.add(section(
        "Image and PDF",
        &[
            ("Zoom in", "plus"),
            ("Zoom out", "minus"),
            ("Fit to window", "0"),
            ("Actual size", "1"),
            ("Page down", "Page_Down"),
            ("Page up", "Page_Up"),
        ],
    ));
    dialog.add(section("Window", &[("Full screen", "f")]));
    dialog.present(Some(parent));
}

pub fn about(parent: &impl IsA<gtk::Widget>) {
    ndl::AboutDialog::builder()
        .application_icon(ICON)
        .application_name(tr("Preview"))
        .developer_name("Nodalix")
        .version(env!("CARGO_PKG_VERSION"))
        .comments(tr("A file previewer for Nodalix."))
        .license_type(gtk::License::Gpl30)
        .build()
        .present(Some(parent));
}
