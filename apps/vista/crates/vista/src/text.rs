//! Text, source code, configuration files: highlighted, read only.

use ndl::gtk;
use nodalia_gtk as ndl;
use sourceview5 as sv;
use sv::prelude::*;

use crate::i18n::tr;

/// Whether a type is prose, which wraps, rather than code, which does not.
fn wraps(mime: &str) -> bool {
    matches!(
        mime,
        "text/plain" | "text/markdown" | "text/x-markdown" | "text/html"
    )
}

pub fn view(name: &str, mime: &str, text: &str, truncated: bool) -> gtk::Widget {
    let buffer = sv::Buffer::new(None);
    buffer.set_text(text);
    buffer.set_highlight_matching_brackets(false);
    if let Some(language) = sv::LanguageManager::default().guess_language(Some(name), Some(mime)) {
        buffer.set_language(Some(&language));
    }
    let scheme = if ndl::StyleManager::default().is_dark() {
        "Adwaita-dark"
    } else {
        "Adwaita"
    };
    buffer.set_style_scheme(sv::StyleSchemeManager::default().scheme(scheme).as_ref());

    let view = sv::View::with_buffer(&buffer);
    view.add_css_class("vista-text");
    view.set_editable(false);
    view.set_cursor_visible(false);
    view.set_monospace(true);
    view.set_show_line_numbers(true);
    view.set_left_margin(12);
    view.set_right_margin(12);
    view.set_wrap_mode(if wraps(mime) {
        gtk::WrapMode::WordChar
    } else {
        gtk::WrapMode::None
    });
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_child(Some(&view));
    scroll.set_hexpand(true);
    scroll.set_vexpand(true);

    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    column.append(&scroll);
    if truncated {
        let note = gtk::Label::new(Some(tr("Only the start of the file is shown.")));
        note.add_css_class("vista-note");
        note.set_xalign(0.0);
        column.append(&note);
    }
    column.upcast()
}
