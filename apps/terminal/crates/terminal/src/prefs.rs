//! Preferences, the shortcut list and the About window.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use ndl::gtk::{self, prelude::*};
use nodalia_gtk as ndl;
use terminal_core::settings::{MAX_FONT, MAX_SCROLLBACK, MIN_FONT};
use terminal_core::{Appearance, CursorShape, Settings};

use crate::i18n::tr;

pub fn settings_file() -> Option<PathBuf> {
    Settings::path(
        std::env::var("XDG_CONFIG_HOME").ok().as_deref(),
        std::env::var("HOME").ok().as_deref(),
    )
}

pub fn load() -> Settings {
    settings_file().map_or_else(Settings::default, |f| Settings::load(&f))
}

fn save(settings: &Settings) {
    if let Some(file) = settings_file() {
        let _ = settings.save(&file);
    }
}

/// Makes the window light, dark, or what the system is.
pub fn apply_appearance(appearance: Appearance) {
    ndl::StyleManager::default().set_color_scheme(match appearance {
        Appearance::System => ndl::ColorScheme::Default,
        Appearance::Light => ndl::ColorScheme::ForceLight,
        Appearance::Dark => ndl::ColorScheme::ForceDark,
    });
}

fn combo(title: &'static str, labels: &[&'static str], selected: usize) -> ndl::ComboRow {
    let labels: Vec<&'static str> = labels.iter().map(|l| tr(l)).collect();
    let row = ndl::ComboRow::builder()
        .title(tr(title))
        .model(&gtk::StringList::new(&labels))
        .build();
    row.set_selected(selected as u32);
    row
}

/// `changed` runs after each change has been stored, so open terminals can follow it.
pub fn show(
    parent: &impl IsA<gtk::Widget>,
    settings: Rc<RefCell<Settings>>,
    changed: impl Fn() + 'static,
) {
    let changed = Rc::new(changed);
    let current = *settings.borrow();
    let update = {
        let (settings, changed) = (settings.clone(), changed.clone());
        move |edit: &dyn Fn(&mut Settings)| {
            let mut s = settings.borrow_mut();
            edit(&mut s);
            *s = s.clamped();
            save(&s);
            drop(s);
            changed();
        }
    };
    let update = Rc::new(update);

    let look = ndl::PreferencesGroup::builder().title(tr("Look")).build();
    let appearance = combo(
        "Appearance",
        &["Follow the system", "Light", "Dark"],
        match current.appearance {
            Appearance::System => 0,
            Appearance::Light => 1,
            Appearance::Dark => 2,
        },
    );
    {
        let update = update.clone();
        appearance.connect_selected_notify(move |row| {
            let value = match row.selected() {
                1 => Appearance::Light,
                2 => Appearance::Dark,
                _ => Appearance::System,
            };
            apply_appearance(value);
            update(&|s| s.appearance = value);
        });
    }
    look.add(&appearance);

    let size = ndl::SpinRow::with_range(MIN_FONT, MAX_FONT, 1.0);
    size.set_title(tr("Font size"));
    size.set_value(current.font_size);
    {
        let update = update.clone();
        size.connect_value_notify(move |row| {
            let value = row.value();
            update(&|s| s.font_size = value);
        });
    }
    look.add(&size);

    let cursor = combo(
        "Cursor",
        &["Block", "Beam", "Underline"],
        match current.cursor {
            CursorShape::Block => 0,
            CursorShape::Beam => 1,
            CursorShape::Underline => 2,
        },
    );
    {
        let update = update.clone();
        cursor.connect_selected_notify(move |row| {
            let value = match row.selected() {
                1 => CursorShape::Beam,
                2 => CursorShape::Underline,
                _ => CursorShape::Block,
            };
            update(&|s| s.cursor = value);
        });
    }
    look.add(&cursor);

    let blink = ndl::SwitchRow::builder()
        .title(tr("Blinking cursor"))
        .active(current.cursor_blink)
        .build();
    {
        let update = update.clone();
        blink.connect_active_notify(move |row| {
            let value = row.is_active();
            update(&|s| s.cursor_blink = value);
        });
    }
    look.add(&blink);

    let behaviour = ndl::PreferencesGroup::builder()
        .title(tr("Behaviour"))
        .build();
    let history = ndl::SpinRow::with_range(0.0, f64::from(MAX_SCROLLBACK), 1000.0);
    history.set_title(tr("Scrollback"));
    history.set_subtitle(tr("Lines kept above the screen"));
    history.set_value(f64::from(current.scrollback));
    {
        let update = update.clone();
        history.connect_value_notify(move |row| {
            let value = row.value().round() as u32;
            update(&|s| s.scrollback = value);
        });
    }
    behaviour.add(&history);
    let copy = ndl::SwitchRow::builder()
        .title(tr("Copy when selecting"))
        .subtitle(tr("Selecting text copies it, without Ctrl+Shift+C"))
        .active(current.copy_on_select)
        .build();
    {
        let update = update.clone();
        copy.connect_active_notify(move |row| {
            let value = row.is_active();
            update(&|s| s.copy_on_select = value);
        });
    }
    behaviour.add(&copy);

    let page = ndl::PreferencesPage::new();
    page.set_title(tr("Preferences"));
    page.add(&look);
    page.add(&behaviour);
    let dialog = ndl::PreferencesDialog::new();
    dialog.set_title(tr("Preferences"));
    dialog.add(&page);
    dialog.present(Some(parent));
}

const SECTIONS: &[nodalix_ui::Section] = &[
    (
        "Tabs",
        &[
            ("New tab", "<Control><Shift>t"),
            ("New window", "<Control><Shift>n"),
            ("Next tab", "<Control>Page_Down"),
            ("Previous tab", "<Control>Page_Up"),
            ("Go to tab", "<Alt>1"),
        ],
    ),
    (
        "Splits",
        &[
            ("Split right", "<Control><Shift>o"),
            ("Split down", "<Control><Shift>e"),
            ("Go to split", "<Control><Shift>Right"),
            ("Enlarge split", "<Control><Shift>Return"),
            ("Close split or tab", "<Control><Shift>w"),
        ],
    ),
    (
        "Edit",
        &[
            ("Copy", "<Control><Shift>c"),
            ("Paste", "<Control><Shift>v"),
            ("Select all", "<Control><Shift>a"),
            ("Find", "<Control><Shift>f"),
        ],
    ),
    (
        "View",
        &[
            ("Fullscreen", "F11"),
            ("Zoom in", "<Control>plus"),
            ("Zoom out", "<Control>minus"),
            ("Reset zoom", "<Control>0"),
        ],
    ),
    (
        "Window",
        &[
            ("Command palette", "<Control><Shift>p"),
            ("Preferences", "<Control>comma"),
            ("Keyboard shortcuts", "<Control>question"),
        ],
    ),
];

pub fn shortcuts(parent: &impl IsA<gtk::Widget>) {
    nodalix_ui::shortcuts(parent, tr, SECTIONS);
}

pub fn about(parent: &impl IsA<gtk::Widget>) {
    nodalix_ui::about(
        parent,
        crate::ICON,
        tr("Terminal"),
        tr("A terminal for Nodalix."),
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
