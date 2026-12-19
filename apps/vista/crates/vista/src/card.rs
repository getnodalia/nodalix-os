//! The card for what has no preview: its icon, its name and its details.

use ndl::gtk::{self, gio, glib, prelude::*};
use nodalia_gtk as ndl;

use crate::i18n::tr;

pub struct Details {
    pub name: String,
    pub mime: String,
    pub size: Option<u64>,
    pub modified: Option<i64>,
    /// What to say about it instead of the kind of file.
    pub note: Option<String>,
    /// How many things a folder holds.
    pub items: Option<usize>,
}

/// The first icon of a content type that the theme has.
fn icon_for(mime: &str) -> String {
    gio::content_type_get_symbolic_icon(mime)
        .downcast::<gio::ThemedIcon>()
        .ok()
        .map(|t| t.names())
        .unwrap_or_default()
        .into_iter()
        .find(|n| ndl::has_icon(n))
        .map_or_else(|| "text-x-generic-symbolic".to_string(), |n| n.to_string())
}

pub fn page(details: &Details, open: impl Fn() + 'static) -> gtk::Widget {
    let mut lines = Vec::new();
    if let Some(note) = &details.note {
        lines.push(note.clone());
    } else if !details.mime.is_empty() {
        lines.push(gio::content_type_get_description(&details.mime).to_string());
    }
    if let Some(items) = details.items {
        lines.push(format!(
            "{items} {}",
            if items == 1 { tr("item") } else { tr("items") }
        ));
    }
    if let Some(size) = details.size {
        lines.push(archivador_core::format::size(size));
    }
    if let Some(modified) = details.modified {
        if let Ok(time) = glib::DateTime::from_unix_local(modified) {
            if let Ok(text) = time.format("%x %X") {
                lines.push(text.to_string());
            }
        }
    }
    let status = ndl::StatusPage::builder()
        .icon_name(if details.items.is_some() {
            "folder-symbolic".to_string()
        } else {
            icon_for(&details.mime)
        })
        .title(&details.name)
        .description(lines.join("\n"))
        .build();
    let button = gtk::Button::with_label(tr("Open"));
    button.add_css_class("suggested-action");
    button.add_css_class("pill");
    button.set_halign(gtk::Align::Center);
    button.connect_clicked(move |_| open());
    status.set_child(Some(&button));
    status.add_css_class("vista-stage");
    status.upcast()
}
