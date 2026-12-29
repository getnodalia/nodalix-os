// SPDX-License-Identifier: GPL-3.0-or-later
//! Everything that can be asked of Archivador, by key, menu or button, and when it makes sense.

use archivador_core::archive;
use archivador_core::entry::SortKey;
use archivador_core::settings::View;

use crate::i18n::tr;
use crate::pane::Pane;
use crate::system;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Back,
    Forward,
    Up,
    Home,
    Refresh,
    Open,
    OpenInTab,
    OpenWith,
    Preview,
    Properties,
    NewFolder,
    NewFile,
    Rename,
    Duplicate,
    Copy,
    Cut,
    CopyPath,
    Paste,
    SelectAll,
    Trash,
    Delete,
    Restore,
    EmptyTrash,
    Undo,
    Redo,
    Favorite,
    Customize,
    Terminal,
    Extract,
    Compress,
    Send,
    ConnectServer,
    Search,
    Location,
    ShowHidden,
    Descending,
    Sort(SortKey),
    Show(View),
    NewTab,
    NextTab,
    PreviousTab,
    Split,
    Close,
    Preferences,
    Shortcuts,
    About,
}

/// The keys of each, in the order the shortcuts are tried.
pub const ACCELS: &[(&str, Act)] = &[
    ("<Alt>Left", Act::Back),
    ("Backspace", Act::Back),
    ("<Alt>Right", Act::Forward),
    ("<Alt>Up", Act::Up),
    ("<Alt>Home", Act::Home),
    ("F5", Act::Refresh),
    ("<Control>R", Act::Refresh),
    ("<Control><Shift>N", Act::NewFolder),
    ("<Control><Shift>C", Act::CopyPath),
    ("<Control>A", Act::SelectAll),
    ("F2", Act::Rename),
    ("<Control>D", Act::Duplicate),
    ("<Shift>Delete", Act::Delete),
    ("Delete", Act::Trash),
    ("<Control>O", Act::Open),
    ("<Control>Enter", Act::OpenInTab),
    ("<Control>T", Act::NewTab),
    ("<Control>Tab", Act::NextTab),
    ("<Control>PageDown", Act::NextTab),
    ("<Control><Shift>Tab", Act::PreviousTab),
    ("<Control>PageUp", Act::PreviousTab),
    ("F3", Act::Split),
    ("<Alt>Enter", Act::Properties),
    ("<Control>F", Act::Search),
    ("<Control>L", Act::Location),
    ("<Control>H", Act::ShowHidden),
    ("<Control>1", Act::Show(View::List)),
    ("<Control>2", Act::Show(View::Grid)),
    ("<Control>3", Act::Show(View::Columns)),
    ("<Control>W", Act::Close),
    ("<Control>Comma", Act::Preferences),
    ("<Control><Shift>Z", Act::Redo),
    ("<Control>Y", Act::Redo),
    ("<Control>Z", Act::Undo),
    ("<Control>Questionmark", Act::Shortcuts),
];

/// The keys shown beside an action in a menu.
pub fn shortcut(act: Act) -> &'static str {
    match act {
        Act::Copy => "<Control>C",
        Act::Cut => "<Control>X",
        Act::Paste => "<Control>V",
        Act::Preview => "Space",
        _ => ACCELS
            .iter()
            .find(|(_, a)| *a == act)
            .map_or("", |(keys, _)| keys),
    }
}

/// What the window knows that decides which actions make sense.
#[derive(Debug, Clone, Copy, Default)]
pub struct Can {
    pub undo: bool,
    pub redo: bool,
    /// Choosing a file for another program: nothing is packed, and Ctrl+W cancels.
    pub choosing: bool,
}

fn archives_selected(pane: &Pane) -> bool {
    let selected = pane.selected();
    !selected.is_empty()
        && selected
            .iter()
            .all(|e| !e.is_dir && archive::stem(&e.name).is_some())
}

/// Whether `act` makes sense for what is selected in `pane` and where it is.
pub fn enabled(act: Act, pane: &Pane, can: Can) -> bool {
    let trash = pane.is_in_trash();
    let folder = !pane.is_virtual();
    let selected = pane.selection.len();
    let some = selected > 0;
    match act {
        Act::Back => pane.can_go_back(),
        Act::Forward => pane.can_go_forward(),
        Act::Up => pane.parent().is_some(),
        Act::Open | Act::Preview | Act::Properties | Act::Copy | Act::Cut | Act::Send => {
            some && !trash
        }
        Act::OpenWith | Act::Rename => selected == 1 && !trash,
        Act::Trash => some && !trash,
        Act::OpenInTab | Act::Customize => pane.selected_folder().is_some() && !can.choosing,
        Act::Favorite => pane.selected_folder().is_some(),
        Act::CopyPath => !trash && (some || folder),
        Act::NewFolder | Act::NewFile | Act::Terminal | Act::Paste => folder,
        Act::Duplicate => some && folder,
        Act::Restore => some && trash,
        Act::Delete => some,
        Act::Compress => some && folder && !can.choosing,
        Act::Extract => folder && !can.choosing && archives_selected(pane),
        Act::EmptyTrash => trash && !pane.rows().is_empty(),
        Act::Undo => can.undo && !can.choosing,
        Act::Redo => can.redo && !can.choosing,
        Act::Split | Act::NewTab | Act::NextTab | Act::PreviousTab => !can.choosing,
        _ => true,
    }
}

/// A line of a menu: its words, its icon and what it does.
pub struct Line {
    pub act: Act,
    pub label: &'static str,
    pub icon: &'static str,
    /// Drawn in red: something is lost.
    pub danger: bool,
}

fn line(act: Act, label: &'static str, icon: &'static str) -> Line {
    Line {
        act,
        label: tr(label),
        icon,
        danger: false,
    }
}

fn danger(act: Act, label: &'static str, icon: &'static str) -> Line {
    Line {
        danger: true,
        ..line(act, label, icon)
    }
}

/// The menu of a right click, on files or on the empty part of the folder, one block a section.
pub fn context_menu(pane: &Pane, on_files: bool, pinned: bool, can: Can) -> Vec<Vec<Line>> {
    // The recent files have no empty part to ask a menu of.
    if !on_files && system::is_recent(pane.dir()) {
        return Vec::new();
    }
    if pane.is_in_trash() {
        return if on_files {
            vec![
                vec![line(Act::Restore, "Restore", "undo")],
                vec![danger(Act::Delete, "Delete permanently…", "delete")],
            ]
        } else {
            vec![vec![danger(Act::EmptyTrash, "Empty the trash…", "delete")]]
        };
    }
    let mut sections: Vec<Vec<Line>> = Vec::new();
    if on_files {
        let folder = pane.selected_folder().is_some();
        sections.push(vec![
            line(Act::Open, "Open", "open"),
            line(Act::OpenInTab, "Open in new tab", "plus"),
            line(Act::Preview, "Preview", "info"),
            line(Act::OpenWith, "Open With…", "external-link"),
        ]);
        let mut edit = vec![
            line(Act::Copy, "Copy", "copy"),
            line(Act::Cut, "Cut", "cut"),
            line(Act::Rename, "Rename…", "pencil"),
            line(Act::Duplicate, "Duplicate", "copy"),
            line(Act::CopyPath, "Copy location", "copy"),
        ];
        if folder {
            let label = if pinned {
                "Remove from Favorites"
            } else {
                "Add to Favorites"
            };
            edit.push(line(Act::Favorite, label, "star"));
        }
        sections.push(edit);
        let mut share = Vec::new();
        if folder {
            share.push(line(Act::Customize, "Customize folder…", "palette"));
            share.push(line(Act::Terminal, "Open in Terminal", "terminal"));
        }
        share.push(line(Act::Extract, "Extract here", "package"));
        share.push(line(Act::Compress, "Compress…", "archive"));
        share.push(line(Act::Send, "Send with LocalSend…", "send"));
        share.push(line(Act::Properties, "More information", "info"));
        sections.push(share);
        sections.push(vec![danger(Act::Trash, "Move to the trash", "delete")]);
    } else {
        sections.push(vec![
            line(Act::NewFolder, "New folder", "folder-plus"),
            line(Act::NewFile, "New text file", "file-text"),
            line(Act::Paste, "Paste", "paste"),
            line(Act::Undo, "Undo", "undo"),
            line(Act::Redo, "Redo", "redo"),
            line(Act::Terminal, "Open in Terminal", "terminal"),
            line(Act::CopyPath, "Copy location", "copy"),
            line(Act::SelectAll, "Select all", "check-square"),
        ]);
    }
    // What does not make sense here is left out of a menu.
    for section in &mut sections {
        section.retain(|l| enabled(l.act, pane, can));
    }
    sections.retain(|s| !s.is_empty());
    sections
}

/// The menu at the end of the header.
pub fn main_menu() -> Vec<Vec<Line>> {
    vec![
        vec![
            line(Act::NewTab, "New tab", "plus"),
            line(Act::Split, "Split view", "split-window"),
        ],
        vec![
            line(Act::NewFolder, "New folder", "folder-plus"),
            line(Act::NewFile, "New text file", "file-text"),
            line(Act::Terminal, "Open in Terminal", "terminal"),
            line(Act::SelectAll, "Select all", "check-square"),
            line(Act::Refresh, "Refresh", "refresh"),
            line(Act::ConnectServer, "Connect to a server…", "network"),
        ],
        vec![
            line(Act::Preferences, "Preferences", "settings"),
            line(Act::Shortcuts, "Keyboard shortcuts", "keyboard"),
            line(Act::About, "About", "info"),
        ],
    ]
}

/// The sort keys of the view menu.
pub const SORTS: &[(SortKey, &str)] = &[
    (SortKey::Name, "Name"),
    (SortKey::Modified, "Modified"),
    (SortKey::Size, "Size"),
    (SortKey::Kind, "Type"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shortcut_parses() {
        for (keys, act) in ACCELS {
            assert!(
                nodalix_nui::accel::parse(keys).is_some(),
                "{keys} for {act:?} does not parse"
            );
        }
        for (title, items) in crate::i18n::SECTIONS {
            for (name, keys) in *items {
                assert!(
                    nodalix_nui::accel::parse(keys).is_some(),
                    "{keys} for {title}/{name}"
                );
            }
        }
    }
}
