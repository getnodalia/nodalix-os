//! The list of keyboard shortcuts, as every Nodalix app shows it.

use ndl::gtk::{self, prelude::*};
use nodalia_gtk as ndl;

use crate::i18n::tr;
use crate::sheet;

const SECTIONS: &[nodalix_ui::Section] = &[
    (
        "Navigation",
        &[
            ("Back", "<Alt>Left"),
            ("Forward", "<Alt>Right"),
            ("Parent folder", "<Alt>Up"),
            ("Home", "<Alt>Home"),
            ("Type a location", "<Ctrl>l"),
            ("Search", "<Ctrl>f"),
            ("Refresh", "F5"),
        ],
    ),
    (
        "Files",
        &[
            ("Open", "<Ctrl>o"),
            ("Preview", "space"),
            ("More information", "<Alt>Return"),
            ("New folder", "<Ctrl><Shift>n"),
            ("Rename", "F2"),
            ("Duplicate", "<Ctrl>d"),
            ("Copy", "<Ctrl>c"),
            ("Cut", "<Ctrl>x"),
            ("Paste", "<Ctrl>v"),
            ("Copy location", "<Ctrl><Shift>c"),
            ("Select all", "<Ctrl>a"),
            ("Move to the trash", "Delete"),
            ("Delete permanently", "<Shift>Delete"),
        ],
    ),
    (
        "View",
        &[
            ("List", "<Ctrl>1"),
            ("Grid", "<Ctrl>2"),
            ("Columns", "<Ctrl>3"),
            ("Show hidden files", "<Ctrl>h"),
            ("Split view", "F3"),
        ],
    ),
    (
        "Tabs and window",
        &[
            ("New tab", "<Ctrl>t"),
            ("Open in new tab", "<Ctrl>Return"),
            ("Next tab", "<Ctrl>Tab"),
            ("Previous tab", "<Ctrl><Shift>Tab"),
            ("Close tab", "<Ctrl>w"),
            ("Preferences", "<Ctrl>comma"),
            ("Keyboard shortcuts", "<Ctrl>question"),
        ],
    ),
];

/// The keys of an accelerator, one per keycap.
fn keys(accelerator: &str) -> gtk::Box {
    let keys = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    keys.set_valign(gtk::Align::Center);
    let label = gtk::accelerator_parse(accelerator).map_or_else(
        || accelerator.into(),
        |(key, mods)| gtk::accelerator_get_label(key, mods),
    );
    for part in label.split('+').filter(|part| !part.is_empty()) {
        let cap = gtk::Label::new(Some(part));
        cap.add_css_class("keycap");
        keys.append(&cap);
    }
    keys
}

/// NDL's own shortcuts dialog titles its header after the window, not the list, so this is the
/// same list on Archivador's sheet.
pub fn present(parent: &impl IsA<gtk::Widget>) {
    let column = sheet::column();
    for (title, items) in SECTIONS {
        let group = ndl::PreferencesGroup::builder().title(tr(title)).build();
        for (name, accelerator) in *items {
            let row = ndl::ActionRow::builder().title(tr(name)).build();
            row.add_suffix(&keys(accelerator));
            group.add(&row);
        }
        column.append(&group);
    }
    sheet::dialog(tr("Keyboard shortcuts"), 520, &column).present(Some(parent));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::ES;

    #[test]
    fn every_shortcut_is_translated() {
        let missing = nodalix_ui::lacking(nodalix_ui::texts(SECTIONS), ES);
        assert!(missing.is_empty(), "{missing:?}");
    }
}
