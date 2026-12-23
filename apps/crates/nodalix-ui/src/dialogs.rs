//! The windows every app has the same way: the shortcut list, About, the notice and the question
//! about changes that are not saved.

use std::cell::RefCell;
use std::rc::Rc;

use ndl::gtk::{self, glib, prelude::*};
use nodalia_gtk as ndl;

/// An app's translation function.
pub type Tr = fn(&'static str) -> &'static str;

/// One block of the shortcut list: its title, then each action with its accelerator.
pub type Section = (&'static str, &'static [(&'static str, &'static str)]);

/// Shows `dialog` over `parent` and gives the focus back to where it was when it closes. NDL
/// takes the focus off the window while a dialog is up and does not return it: what is typed next
/// would go to whatever button gets it.
pub fn present(dialog: &ndl::Dialog, parent: &impl IsA<gtk::Widget>) {
    let before = parent
        .as_ref()
        .root()
        .and_then(|root| root.focus())
        .map(|widget| widget.downgrade());
    dialog.connect_closed(move |_| {
        if let Some(widget) = before.as_ref().and_then(glib::WeakRef::upgrade) {
            widget.grab_focus();
        }
    });
    dialog.present(Some(parent));
}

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

/// What was answered to the question about changes that are not saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsaved {
    Cancel,
    Discard,
    Save,
}

/// Asks, over `parent`, whether to save `name` before leaving it, with `warning` under its name,
/// and calls `answer` with what was chosen.
pub fn ask_unsaved(
    parent: &impl IsA<gtk::Widget>,
    tr: Tr,
    name: &str,
    warning: &str,
    answer: impl Fn(Unsaved) + 'static,
) {
    let body = format!("“{name}”\n{warning}");
    let dialog = ndl::AlertDialog::new(Some(tr("Save changes?")), Some(&body));
    dialog.add_response("cancel", tr("Cancel"));
    dialog.add_response("discard", tr("Discard"));
    dialog.add_response("save", tr("Save"));
    dialog.set_response_appearance("discard", ndl::ResponseAppearance::Destructive);
    dialog.set_response_appearance("save", ndl::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("save"));
    dialog.set_close_response("cancel");
    // The dialog only holds weak references to itself: it is kept here until it answers.
    let keep = Rc::new(RefCell::new(Some(dialog.clone())));
    dialog.connect_response(None, move |_, id| {
        keep.borrow_mut().take();
        answer(match id {
            "discard" => Unsaved::Discard,
            "save" => Unsaved::Save,
            _ => Unsaved::Cancel,
        });
    });
    dialog.present(Some(parent));
}

/// A message over `parent` with one button.
pub fn notice(parent: &impl IsA<gtk::Widget>, tr: Tr, heading: &str, body: &str) {
    let dialog = ndl::AlertDialog::new(Some(heading), Some(body));
    dialog.add_response("ok", tr("OK"));
    dialog.set_close_response("ok");
    let keep = Rc::new(RefCell::new(Some(dialog.clone())));
    dialog.connect_response(None, move |_, _| {
        keep.borrow_mut().take();
    });
    dialog.present(Some(parent));
}
