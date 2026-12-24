//! The list of keyboard shortcuts, as every Nodalix app shows it.

use ndl::gtk::{self, prelude::*};
use nodalia_gtk as ndl;

use crate::i18n::{tr, SECTIONS};
use crate::sheet;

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
