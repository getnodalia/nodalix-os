//! The shortcut list and the About window.

use ndl::gtk::{self, prelude::*};
use nodalia_gtk as ndl;

use crate::i18n::tr;
use crate::ICON;

const SECTIONS: &[nodalix_ui::Section] = &[
    (
        "File",
        &[
            ("Open…", "<Control>o"),
            ("Save", "<Control>s"),
            ("Save as…", "<Control><Shift>s"),
            ("Print…", "<Control>p"),
            ("New window", "<Control>n"),
            ("Quit", "<Control>q"),
        ],
    ),
    (
        "Tabs",
        &[
            ("New tab", "<Control>t"),
            ("Close tab", "<Control>w"),
            ("Reopen closed tab", "<Control><Shift>t"),
            ("Next tab", "<Control>Page_Down"),
            ("Previous tab", "<Control>Page_Up"),
        ],
    ),
    (
        "Editing",
        &[
            ("Undo", "<Control>z"),
            ("Redo", "<Control><Shift>z"),
            ("Find", "<Control>f"),
            ("Find and replace", "<Control>h"),
            ("Next match", "<Control>g"),
            ("Previous match", "<Control><Shift>g"),
            ("Go to line", "<Control>l"),
        ],
    ),
    (
        "View",
        &[
            ("Command palette", "<Control><Shift>p"),
            ("Zoom in", "<Control>plus"),
            ("Zoom out", "<Control>minus"),
            ("Actual size", "<Control>0"),
        ],
    ),
];

pub fn shortcuts(parent: &impl IsA<gtk::Widget>) {
    nodalix_ui::shortcuts(parent, tr, SECTIONS);
}

pub fn about(parent: &impl IsA<gtk::Widget>) {
    nodalix_ui::about(
        parent,
        ICON,
        tr("Text Editor"),
        tr("A plain text and code editor for Nodalix."),
        env!("CARGO_PKG_VERSION"),
    );
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_command_of_the_palette_is_translated() {
        let names = crate::window::COMMANDS.iter().map(|(name, _)| *name);
        let missing = nodalix_ui::lacking(names, crate::i18n::ES);
        assert!(missing.is_empty(), "no Spanish for {missing:?}");
    }

    #[test]
    fn the_shortcut_list_is_translated() {
        let missing = nodalix_ui::lacking(nodalix_ui::texts(super::SECTIONS), crate::i18n::ES);
        assert!(missing.is_empty(), "no Spanish for {missing:?}");
    }
}
