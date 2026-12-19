//! The two windows every app has the same way: the shortcut list and About.

use ndl::gtk::{self, prelude::*};
use nodalia_gtk as ndl;

/// An app's translation function.
pub type Tr = fn(&'static str) -> &'static str;

/// One block of the shortcut list: its title, then each action with its accelerator.
pub type Section = (&'static str, &'static [(&'static str, &'static str)]);

/// Shows the shortcut list over `parent`.
pub fn shortcuts(parent: &impl IsA<gtk::Widget>, tr: Tr, sections: &[Section]) {
    let dialog = ndl::ShortcutsDialog::new();
    dialog.set_title(tr("Keyboard shortcuts"));
    for (title, items) in sections {
        let section = ndl::ShortcutsSection::new(Some(tr(title)));
        for (name, accel) in *items {
            section.add(ndl::ShortcutsItem::new(tr(name), accel));
        }
        dialog.add(section);
    }
    dialog.present(Some(parent));
}

/// Shows About over `parent`, with the version of the app's crate.
pub fn about(
    parent: &impl IsA<gtk::Widget>,
    icon: &str,
    name: &str,
    comments: &str,
    version: &str,
) {
    ndl::AboutDialog::builder()
        .application_icon(icon)
        .application_name(name)
        .developer_name("Nodalix")
        .version(version)
        .comments(comments)
        .license_type(gtk::License::Gpl30)
        .build()
        .present(Some(parent));
}

/// Every text a list of sections shows, for the apps' translation tests.
pub fn texts(sections: &[Section]) -> Vec<&'static str> {
    sections
        .iter()
        .flat_map(|(title, items)| std::iter::once(*title).chain(items.iter().map(|(n, _)| *n)))
        .collect()
}
