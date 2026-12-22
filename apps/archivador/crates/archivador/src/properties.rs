//! More information about what is selected: what it is, how big, where, when, who may do what.

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use archivador_core::entry::Entry;
use archivador_core::{format, ops};
use ndl::gtk::{self, gio, glib, prelude::*};
use nodalia_gtk as ndl;

use crate::i18n::{fmt, items, tr};
use crate::{icons, sheet};

fn date(secs: i64) -> String {
    glib::DateTime::from_unix_local(secs)
        .ok()
        .and_then(|d| d.format("%e %b %Y, %H:%M").ok())
        .map(|s| s.trim().to_owned())
        .unwrap_or_default()
}

fn kind(entry: &Entry) -> String {
    if entry.is_dir {
        return tr("Folder").to_owned();
    }
    let (content_type, _) = gio::content_type_guess(Some(&entry.name), None::<&[u8]>);
    gio::content_type_get_description(&content_type).to_string()
}

fn size_text(bytes: u64, files: u64) -> String {
    let size = format::size(bytes);
    if files > 1 {
        format!("{size} · {}", fmt("{} files", &files.to_string()))
    } else {
        size
    }
}

/// What one of the three sets of permission bits allows, in words.
fn access(bits: u32) -> &'static str {
    match (bits & 0o4 != 0, bits & 0o2 != 0) {
        (true, true) => tr("Read and write"),
        (true, false) => tr("Read only"),
        (false, true) => tr("Write only"),
        (false, false) => tr("No access"),
    }
}

fn group(title: &str, rows: &[ndl::ActionRow]) -> ndl::PreferencesGroup {
    let group = ndl::PreferencesGroup::builder().title(title).build();
    for row in rows {
        group.add(row);
    }
    group
}

/// Opens the sheet for `entries`. A folder's size is added up in the background.
pub fn present(parent: &impl IsA<gtk::Widget>, entries: Vec<Entry>) {
    let Some(first) = entries.first().cloned() else {
        return;
    };
    let single = entries.len() == 1;
    let column = sheet::column();

    // What it is: the icon, the name and a line under it that ends with the size.
    let head = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let icon = gtk::Image::new();
    icon.set_pixel_size(80);
    if single {
        icons::show(&icon, &first);
    } else {
        icon.set_icon_name(Some("edit-copy-symbolic"));
    }
    let name = if single {
        first.name.clone()
    } else {
        items(entries.len())
    };
    let title = gtk::Label::new(Some(&name));
    title.add_css_class("title-3");
    title.set_wrap(true);
    title.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    title.set_justify(gtk::Justification::Center);
    title.set_max_width_chars(30);
    let subtitle = gtk::Label::new(None);
    subtitle.add_css_class("dim-label");
    head.append(&icon);
    head.append(&title);
    head.append(&subtitle);
    column.append(&head);

    let mut general = Vec::new();
    if single {
        general.push(sheet::info_row(tr("Type"), &kind(&first)).0);
    }
    let (size_row, size) = sheet::info_row(tr("Size"), tr("Calculating…"));
    general.push(size_row);
    let parents: Vec<Option<&Path>> = entries.iter().map(|e| e.path.parent()).collect();
    if let Some(dir) = parents[0].filter(|_| parents.iter().all(|p| *p == parents[0])) {
        let dir = dir.to_string_lossy().into_owned();
        let (row, _) = sheet::info_row(tr("Location"), &dir);
        let copy = gtk::Button::from_icon_name("edit-copy-symbolic");
        copy.add_css_class("flat");
        copy.set_valign(gtk::Align::Center);
        copy.set_tooltip_text(Some(tr("Copy location")));
        copy.connect_clicked(move |button| button.clipboard().set_text(&dir));
        row.add_suffix(&copy);
        general.push(row);
    }
    column.append(&group(tr("General"), &general));

    let meta = single.then(|| first.path.symlink_metadata().ok()).flatten();
    if let Some(meta) = meta {
        let mut dates = vec![sheet::info_row(tr("Modified"), &date(meta.mtime())).0];
        // Not every file system keeps the day a file was made.
        if let Some(made) = meta
            .created()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .and_then(|d| i64::try_from(d.as_secs()).ok())
        {
            dates.push(sheet::info_row(tr("Created"), &date(made)).0);
        }
        dates.push(sheet::info_row(tr("Accessed"), &date(meta.atime())).0);
        column.append(&group(tr("Dates"), &dates));

        let mode = meta.permissions().mode();
        let rows: Vec<ndl::ActionRow> = [("Owner", 6), ("Group", 3), ("Others", 0)]
            .into_iter()
            .map(|(who, shift)| sheet::info_row(tr(who), access(mode >> shift)).0)
            .collect();
        let permissions = group(tr("Permissions"), &rows);
        permissions.set_description(Some(&format::permissions(mode)));
        column.append(&permissions);
    }

    sheet::dialog(tr("More information"), 440, &column).present(Some(parent));

    // Adding up a big folder takes a while: do it off the main thread.
    let what = single.then(|| kind(&first));
    let paths: Vec<PathBuf> = entries.into_iter().map(|e| e.path).collect();
    glib::spawn_future_local(async move {
        let totals = gio::spawn_blocking(move || {
            paths.iter().fold((0, 0), |(bytes, files), path| {
                let (b, f) = ops::tree_size(path);
                (bytes + b, files + f)
            })
        })
        .await;
        let text = match totals {
            Ok((bytes, files)) => size_text(bytes, files),
            Err(_) => "?".to_owned(),
        };
        size.set_label(&text);
        size.set_tooltip_text(Some(&text));
        subtitle.set_label(&match what {
            Some(what) => format!("{what} · {text}"),
            None => text,
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_bits_in_words() {
        assert_eq!(access(0o7), tr("Read and write"));
        assert_eq!(access(0o5), tr("Read only"));
        assert_eq!(access(0o2), tr("Write only"));
        assert_eq!(access(0o1), tr("No access"));
    }
}
