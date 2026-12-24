//! "Open With…": the applications that open a file, on an NDL sheet. The one the desktop uses is
//! marked; choosing another opens the file with it this once, and the default stays as it is.

use std::path::Path;

use ndl::gtk::{self, gio, glib, prelude::*};
use nodalia_gtk as ndl;

use crate::i18n::{fmt, tr};
use crate::sheet::{self, escape};

/// The type of the file as the desktop knows it, from its content when the name does not say.
fn content_type(path: &Path, is_dir: bool) -> glib::GString {
    if is_dir {
        return "inode/directory".into();
    }
    gio::File::for_path(path)
        .query_info(
            "standard::content-type",
            gio::FileQueryInfoFlags::NONE,
            gio::Cancellable::NONE,
        )
        .ok()
        .and_then(|info| info.content_type())
        .unwrap_or_else(|| gio::content_type_guess(Some(path), None::<&[u8]>).0)
}

/// Whether two entries are the same application.
fn same(a: &gio::AppInfo, b: &gio::AppInfo) -> bool {
    match (a.id(), b.id()) {
        (Some(a), Some(b)) => a == b,
        _ => a.equal(b),
    }
}

/// Opens the sheet for `path`. `failed` gets the message when the application does not start.
pub fn present(
    parent: &impl IsA<gtk::Widget>,
    path: &Path,
    is_dir: bool,
    failed: impl Fn(String) + 'static,
) {
    let kind = content_type(path, is_dir);
    let default = gio::AppInfo::default_for_type(&kind, false);
    let mut recommended = gio::AppInfo::recommended_for_type(&kind);
    // The one the desktop uses goes first.
    if let Some(default) = &default {
        recommended.retain(|app| !same(app, default));
        recommended.insert(0, default.clone());
    }
    recommended.retain(AppInfoExt::should_show);
    let mut others = gio::AppInfo::all();
    others.retain(|app| app.should_show() && !recommended.iter().any(|r| same(r, app)));
    others.sort_by_key(|app| app.display_name().to_lowercase());

    let column = sheet::column();
    let dialog = sheet::dialog(tr("Open With…"), 420, &column);
    let failed = std::rc::Rc::new(failed);
    let file = gio::File::for_path(path);
    let context = parent
        .clone()
        .upcast::<gtk::Widget>()
        .display()
        .app_launch_context();

    for (title, apps) in [
        ("Recommended", &recommended),
        ("Other applications", &others),
    ] {
        if apps.is_empty() {
            continue;
        }
        let group = ndl::PreferencesGroup::builder().title(tr(title)).build();
        for app in apps {
            let row = ndl::ActionRow::builder()
                .title(escape(&app.display_name()))
                .build();
            row.set_activatable(true);
            let icon = gtk::Image::new();
            icon.set_pixel_size(32);
            match app.icon() {
                Some(gicon) => icon.set_from_gicon(&gicon),
                None => icon.set_icon_name(Some("application-x-executable")),
            }
            row.add_prefix(&icon);
            if default.as_ref().is_some_and(|d| same(d, app)) {
                let mark = gtk::Label::new(Some(tr("Default")));
                mark.add_css_class("dim-label");
                row.add_suffix(&mark);
            }
            let (app, file, context) = (app.clone(), file.clone(), context.clone());
            let (dialog, failed) = (dialog.clone(), failed.clone());
            row.connect_activated(move |_| {
                if let Err(error) = app.launch(std::slice::from_ref(&file), Some(&context)) {
                    failed(format!(
                        "{}: {error}",
                        fmt("Can't open {}", &app.display_name())
                    ));
                }
                dialog.force_close();
            });
            group.add(&row);
        }
        column.append(&group);
    }
    if recommended.is_empty() && others.is_empty() {
        let none = gtk::Label::new(Some(tr("No applications found")));
        none.add_css_class("dim-label");
        column.append(&none);
    }
    dialog.present(Some(parent));
}
