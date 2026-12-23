//! What "Information" shows about the file on screen.

use std::path::{Path, PathBuf};

use ndl::gtk::{self, gio, glib, prelude::*};
use nodalia_gtk as ndl;

use crate::i18n::tr;

/// Shows the file's details over `parent`, with `known`, what the preview found out about it.
pub fn show(parent: &impl IsA<gtk::Widget>, path: PathBuf, known: Vec<(&'static str, String)>) {
    let parent = parent.as_ref().downgrade();
    glib::spawn_future_local(async move {
        let info = gio::File::for_path(&path)
            .query_info_future(
                "standard::content-type,standard::display-name,standard::size,standard::type,time::modified",
                gio::FileQueryInfoFlags::NONE,
                glib::Priority::DEFAULT,
            )
            .await
            .ok();
        if let Some(parent) = parent.upgrade() {
            present(&parent, lines(&path, info.as_ref(), known));
        }
    });
}

fn lines(
    path: &Path,
    info: Option<&gio::FileInfo>,
    known: Vec<(&'static str, String)>,
) -> Vec<(&'static str, String)> {
    let mut lines = Vec::new();
    let name = info
        .map(|i| i.display_name().to_string())
        .or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()));
    if let Some(name) = name {
        lines.push((tr("Name"), name));
    }
    if let Some(info) = info {
        if let Some(mime) = info.content_type() {
            let kind = gio::content_type_get_description(&mime).to_string();
            lines.push((tr("Kind"), kind));
        }
        if info.file_type() != gio::FileType::Directory {
            let size = archivador_core::format::size(info.size().max(0) as u64);
            lines.push((tr("Size"), size));
        }
    }
    lines.extend(known);
    let modified = info
        .and_then(|i| i.modification_date_time())
        .and_then(|t| t.to_local().ok())
        .and_then(|t| t.format("%x %X").ok());
    if let Some(modified) = modified {
        lines.push((tr("Modified"), modified.to_string()));
    }
    if let Some(folder) = path.parent() {
        lines.push((tr("Folder"), tidy(folder)));
    }
    lines
}

/// A folder with `~` for the home folder.
fn tidy(folder: &Path) -> String {
    match folder.strip_prefix(glib::home_dir()) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => folder.display().to_string(),
    }
}

fn present(parent: &gtk::Widget, lines: Vec<(&'static str, String)>) {
    let group = ndl::PreferencesGroup::new();
    for (label, value) in lines {
        // Rows read Pango markup: a file called "a<b" must not break it.
        let row = ndl::ActionRow::builder()
            .title(label)
            .subtitle(glib::markup_escape_text(&value))
            .build();
        group.add(&row);
    }
    let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
    page.add_css_class("vista-info");
    page.append(&group);
    let scroller = gtk::ScrolledWindow::new();
    scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroller.set_propagate_natural_height(true);
    scroller.set_child(Some(&page));

    let header = ndl::HeaderBar::new();
    header.set_title_widget(Some(&ndl::WindowTitle::new(tr("Information"), "")));
    let view = ndl::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&scroller));
    let dialog = ndl::Dialog::new();
    dialog.set_title(tr("Information"));
    dialog.set_content_width(420);
    dialog.set_content_height(540);
    dialog.set_child(Some(&view));
    nodalix_ui::present(&dialog, parent);
}
