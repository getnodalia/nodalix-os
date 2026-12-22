//! The shortcut list and the About window.

use ndl::gtk::{self, prelude::*};
use nodalia_gtk as ndl;

use crate::i18n::tr;
use crate::ICON;

const SECTIONS: &[nodalix_ui::Section] = &[
    (
        "Navigation",
        &[
            ("Previous", "Left"),
            ("Next", "Right"),
            ("Open", "Return"),
            ("Open file…", "<Control>o"),
            ("Information", "<Control>i"),
            ("Print…", "<Control>p"),
            ("Close", "space"),
        ],
    ),
    (
        "Image and PDF",
        &[
            ("Zoom in", "plus"),
            ("Zoom out", "minus"),
            ("Fit to window", "0"),
            ("Actual size", "1"),
            ("Page down", "Page_Down"),
            ("Page up", "Page_Up"),
        ],
    ),
    (
        "PDF",
        &[
            ("Find", "<Control>f"),
            ("Sidebar", "F9"),
            ("Copy", "<Control>c"),
            ("Undo", "<Control>z"),
            ("Save", "<Control>s"),
            ("Save as…", "<Control><Shift>s"),
        ],
    ),
    (
        "Editing pictures",
        &[
            ("Undo", "<Control>z"),
            ("Redo", "<Control><Shift>z"),
            ("Save", "<Control>s"),
            ("Save as…", "<Control><Shift>s"),
        ],
    ),
    ("Window", &[("Full screen", "f"), ("Slideshow", "F5")]),
];

pub fn shortcuts(parent: &impl IsA<gtk::Widget>) {
    nodalix_ui::shortcuts(parent, tr, SECTIONS);
}

pub fn about(parent: &impl IsA<gtk::Widget>) {
    nodalix_ui::about(
        parent,
        ICON,
        tr("Preview"),
        tr("A file previewer for Nodalix."),
        env!("CARGO_PKG_VERSION"),
    );
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_shortcut_list_is_translated() {
        let missing = nodalix_ui::lacking(nodalix_ui::texts(super::SECTIONS), crate::i18n::ES);
        assert!(missing.is_empty(), "no Spanish for {missing:?}");
    }
}
