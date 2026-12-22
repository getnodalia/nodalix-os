//! The NDL sheet Archivador's own dialogs are drawn on: a header with the title and the close
//! button over a column that scrolls when it does not fit, with its groups of rows.

use ndl::gtk::{self, glib, prelude::*};
use nodalia_gtk as ndl;

/// The column of a sheet, spaced as NDL spaces the groups of its preferences.
pub fn column() -> gtk::Box {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 18);
    column.add_css_class("archivador-sheet");
    column
}

/// A dialog titled `title` with `column` in it. It is as tall as what it holds, up to the window.
pub fn dialog(title: &str, width: i32, column: &gtk::Box) -> ndl::Dialog {
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .vexpand(true)
        .child(column)
        .build();
    let view = ndl::ToolbarView::new();
    let header = ndl::HeaderBar::new();
    header.set_title_widget(Some(&ndl::WindowTitle::new(title, "")));
    view.add_top_bar(&header);
    view.set_content(Some(&scroller));
    ndl::Dialog::builder()
        .title(title)
        .child(&view)
        .content_width(width)
        .build()
}

/// The title of a row. NDL reads rows as markup, so what comes from a file or a device is
/// escaped: a name with `&` or `<` would otherwise not show at all.
pub fn escape(text: &str) -> glib::GString {
    glib::markup_escape_text(text)
}

/// A row that says one thing about a file: its name on the left, the value on the right. The
/// label is returned to be filled in later.
pub fn info_row(title: &str, value: &str) -> (ndl::ActionRow, gtk::Label) {
    let label = gtk::Label::new(Some(value));
    label.add_css_class("dim-label");
    label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    label.set_max_width_chars(30);
    label.set_xalign(1.0);
    label.set_tooltip_text(Some(value));
    let row = ndl::ActionRow::builder().title(title).build();
    row.add_suffix(&label);
    (row, label)
}
