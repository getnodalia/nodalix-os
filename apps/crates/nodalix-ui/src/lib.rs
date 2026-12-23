//! What every native Nodalix app shares.

use ndl::gtk;
use nodalia_gtk as ndl;

mod app;
mod dialogs;
mod form;
mod icons;
mod icons_settings;
mod palette;
mod print;

pub use app::{
    action, ask_entry, ask_text, background, closing_keys, color_dot, color_picker, confirm,
    date_button, format_time, icon_button, menu_button, parse_time, rgb, run, time_entry,
    AppWindow, Debounce, MenuLine, COLORS,
};
pub use dialogs::{about, ask_unsaved, notice, present, shortcuts, Unsaved};
pub use form::{form, Form, Words};
pub use nodalix_base::{
    dates, lacking, page_breaks, redundant, spanish, texts, translate, translation_tests,
    untranslated, Section, Settings, Tr, COMMON_ES,
};
pub use palette::{palette, Command};
pub use print::{print_text, run_print};

const BASE: &str = include_str!("base.css");

/// Installs NDL, then Nodalix's base style, then the app's own CSS, all above NDL's sheets. Call
/// once from the application's `startup`.
pub fn init(app_css: &str) {
    ndl::init();
    icons::install();
    let Some(display) = gtk::gdk::Display::default() else {
        return;
    };
    for (css, extra) in [(BASE, 40), (app_css, 50)] {
        let provider = gtk::CssProvider::new();
        provider.load_from_string(css);
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + extra,
        );
    }
}

#[cfg(test)]
mod style_tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn gtk_reads_every_line_of_the_base_style() {
        // Without a display (CI) there is nothing to parse with.
        if gtk::init().is_err() {
            return;
        }
        let wrong = Rc::new(RefCell::new(Vec::new()));
        let provider = gtk::CssProvider::new();
        let found = wrong.clone();
        provider.connect_parsing_error(move |_, section, error| {
            found.borrow_mut().push(format!("{section:?}: {error}"));
        });
        provider.load_from_string(BASE);
        assert_eq!(*wrong.borrow(), Vec::<String>::new());
    }
}
