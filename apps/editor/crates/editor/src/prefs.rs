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
        "File",
        &[
            ("Open…", "<Control>o"),
            ("Save", "<Control>s"),
            ("Save as…", "<Control><Shift>s"),
            ("New window", "<Control>n"),
        ],
    ));
    dialog.add(section(
        "Editing",
        &[
            ("Undo", "<Control>z"),
            ("Redo", "<Control><Shift>z"),
            ("Find", "<Control>f"),
            ("Find and replace", "<Control>h"),
            ("Next match", "<Control>g"),
            ("Previous match", "<Control><Shift>g"),
            ("Go to line", "<Control>l"),
        ],
    ));
    dialog.add(section(
        "View",
        &[
            ("Zoom in", "<Control>plus"),
            ("Zoom out", "<Control>minus"),
            ("Actual size", "<Control>0"),
        ],
    ));
    dialog.present(Some(parent));
}

pub fn about(parent: &impl IsA<gtk::Widget>) {
    ndl::AboutDialog::builder()
        .application_icon(ICON)
        .application_name(tr("Text Editor"))
        .developer_name("Nodalix")
        .version(env!("CARGO_PKG_VERSION"))
        .comments(tr("A plain text and code editor for Nodalix."))
        .license_type(gtk::License::Gpl30)
        .build()
        .present(Some(parent));
}
