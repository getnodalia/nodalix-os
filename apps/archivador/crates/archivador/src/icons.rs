// SPDX-License-Identifier: GPL-3.0-or-later
//! The icons of files and folders, in colour: Nodalia's own folders and pages, or the picture a
//! file or folder carries as its own.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use archivador_core::entry::Entry;
use egui::{Context, TextureHandle, TextureOptions};
use gio::prelude::*;
use glib::UserDirectory;

use crate::folders::{self, Kind};
use crate::{fileicons, pictures, system, thumbs};

const CUSTOM_ICON: &str = "metadata::custom-icon";
/// The colour the user gave a folder, by the name in [`folders::Color::id`]; empty when none.
pub const FOLDER_COLOR: &str = "metadata::nodalix-folder-color";

/// Which kind of folder this is: one of the user's own, which carry a picture of what they
/// hold, the Applications folder, or any other.
pub fn folder_kind(path: &Path) -> Kind {
    use UserDirectory as Dir;
    const SPECIAL: [(Dir, Kind); 8] = [
        (Dir::Documents, Kind::Documents),
        (Dir::Downloads, Kind::Downloads),
        (Dir::Music, Kind::Music),
        (Dir::Pictures, Kind::Pictures),
        (Dir::Videos, Kind::Videos),
        (Dir::Templates, Kind::Templates),
        (Dir::PublicShare, Kind::Public),
        (Dir::Desktop, Kind::Desktop),
    ];
    let home = system::home();
    if path.parent() == Some(home.as_path())
        && path
            .file_name()
            .is_some_and(|n| n == "Aplicaciones" || n == "Applications")
    {
        return Kind::Applications;
    }
    if home == path {
        return Kind::Plain;
    }
    SPECIAL
        .iter()
        .find(|(dir, _)| glib::user_special_dir(*dir).is_some_and(|p| p == path))
        .map_or(Kind::Plain, |(_, kind)| *kind)
}

/// What the file carries as its own, kept in its metadata: a picture, as GNOME's file managers
/// keep it in `metadata::custom-icon` (and Nodalix's Applications folder does for each app), and
/// for a folder the colour it was given.
#[derive(Debug, Clone, Default)]
struct Own {
    icon: Option<PathBuf>,
    color: Option<folders::Color>,
}

fn own(path: &Path) -> Own {
    // Asking about a file in the cloud reaches the server when the mount has not got it yet, and
    // this runs while drawing.
    if system::is_remote(path) {
        return Own::default();
    }
    let attributes = format!("{CUSTOM_ICON},{FOLDER_COLOR}");
    let Ok(info) = gio::File::for_path(path).query_info(
        &attributes,
        gio::FileQueryInfoFlags::NONE,
        gio::Cancellable::NONE,
    ) else {
        return Own::default();
    };
    let icon = info.attribute_string(CUSTOM_ICON).and_then(|value| {
        let file = if value.starts_with('/') {
            Some(PathBuf::from(value.as_str()))
        } else if value.starts_with("file:") {
            gio::File::for_uri(&value).path()
        } else {
            None
        };
        file.filter(|f| f.is_file())
    });
    let color = info
        .attribute_string(FOLDER_COLOR)
        .and_then(|id| folders::Color::from_id(&id));
    Own { icon, color }
}

/// Whether a folder has anything in it that would be shown, so its icon can have papers in it.
/// Places on the network and in the cloud are not looked into.
fn holds_something(path: &Path) -> bool {
    if system::is_remote(path) {
        return false;
    }
    let Ok(children) = std::fs::read_dir(path) else {
        return false;
    };
    children
        .flatten()
        .take(64)
        .any(|child| !child.file_name().to_string_lossy().starts_with('.'))
}

/// The drawing or picture of this file or folder, and whether it is a picture of its own.
fn resolve(entry: &Entry) -> (PathBuf, bool) {
    let own = own(&entry.path);
    if entry.is_dir {
        let kind = folder_kind(&entry.path);
        // The Applications folder carries a picture made from the theme's blue folder; a folder
        // the user gave a picture of their own keeps it. The rest are Nodalia's, in the colour
        // they were given.
        if let Some(picture) = own.icon.filter(|_| kind != Kind::Applications) {
            return (picture, true);
        }
        let color = own.color.unwrap_or(folders::Color::Teal);
        return (
            folders::icon(kind, color, holds_something(&entry.path)),
            false,
        );
    }
    if let Some(icon) = own.icon {
        return (icon, true);
    }
    let content_type = thumbs::content_type(&entry.name);
    (fileicons::icon(&entry.name, &content_type), false)
}

/// The icons drawn so far, and what each file showed last, so that looking it up again is free.
#[derive(Default)]
pub struct Icons {
    textures: HashMap<(PathBuf, u32), Option<TextureHandle>>,
    files: HashMap<PathBuf, (PathBuf, bool)>,
}

impl Icons {
    /// Forgets what each file carries: after a folder is read again, or a folder is customised.
    pub fn forget(&mut self) {
        self.files.clear();
    }

    /// The colour a folder was given, if any.
    pub fn color(path: &Path) -> Option<folders::Color> {
        own(path).color
    }

    /// The texture of the file at `path` drawn `pixels` wide, rasterised once.
    pub fn file(&mut self, ctx: &Context, path: &Path, pixels: u32) -> Option<&TextureHandle> {
        self.textures
            .entry((path.to_path_buf(), pixels))
            .or_insert_with(|| {
                let picture = pictures::load(path, i32::try_from(pixels).ok()?)?;
                let name = format!("icon:{}:{pixels}", path.display());
                Some(ctx.load_texture(name, picture.color_image(), TextureOptions::LINEAR))
            })
            .as_ref()
    }

    /// The icon of this entry, `pixels` wide.
    pub fn entry(&mut self, ctx: &Context, entry: &Entry, pixels: u32) -> Option<&TextureHandle> {
        let (path, _) = self
            .files
            .entry(entry.path.clone())
            .or_insert_with(|| resolve(entry))
            .clone();
        self.file(ctx, &path, pixels)
    }
}
