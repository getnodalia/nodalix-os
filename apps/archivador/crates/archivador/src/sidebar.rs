// SPDX-License-Identifier: GPL-3.0-or-later
//! The places beside the files: the user's folders, the trash, favourites, drives, the network
//! and the cloud.

use std::path::{Path, PathBuf};

use archivador_core::bookmarks::Bookmark;
use archivador_core::cloud::{self, Account};
use archivador_core::{places, servers};
use egui::{vec2, CornerRadius, Rect, Response, Sense, Ui};
use nodalix_nui::theme::Look;
use nodalix_nui::widgets;

use crate::giothread::Device;
use crate::i18n::tr;
use crate::system;
use crate::views::Target;

/// What was asked of the sidebar.
#[derive(Debug, Clone, PartialEq)]
pub enum Side {
    Go(PathBuf),
    NewTab(PathBuf),
    Mount(String),
    Server(String),
    AskServer,
    /// Connect the account's folder, or go there when it is.
    Cloud(Account),
    Disconnect(Account),
    Eject(PathBuf),
    Unpin(PathBuf),
}

/// What the sidebar lists, read from the files it is kept in.
#[derive(Debug, Default)]
pub struct Places {
    standard: Vec<places::Place>,
    pinned: Vec<(Bookmark, bool)>,
    servers: Vec<String>,
    pub clouds: Vec<Account>,
    /// Which of the accounts' folders are mounted, in the order of `clouds`.
    mounted: Vec<bool>,
    trash_full: bool,
}

impl Places {
    /// Reads the folders, favourites, servers and accounts again.
    pub fn load(&mut self) {
        let home = system::home();
        let dirs = std::fs::read_to_string(glib::user_config_dir().join("user-dirs.dirs"))
            .unwrap_or_default();
        let layout = std::fs::read_to_string(system::state_dir().join("nodalix/layout/paths.json"))
            .unwrap_or_default();
        self.standard = places::standard(&home, &dirs, Path::is_dir);
        self.standard
            .extend(places::applications(&home, &layout, Path::is_dir));
        self.clouds = system::load_clouds();
        self.mounted = self
            .clouds
            .iter()
            .map(|a| system::is_mounted(&a.mount_point(&home)))
            .collect();
        self.pinned = system::load_bookmarks()
            .into_iter()
            .filter(|b| system::is_folder(&b.path))
            .map(|b| {
                let cloud = cloud::icon_of(&self.clouds, &home, &b.path).is_some();
                (b, cloud)
            })
            .collect();
        self.servers = system::load_servers();
        self.trash_full = !system::trash().is_empty();
    }

    /// Whether `path` is among the favourites.
    pub fn is_pinned(&self, path: &Path) -> bool {
        self.pinned.iter().any(|(b, _)| b.path == path)
    }
}

/// The icon of one of the user's folders.
fn icon_of(title: &str) -> &'static str {
    match title {
        "Home" => "home",
        "Desktop" => "monitor",
        "Documents" => "file-text",
        "Downloads" => "arrow-down",
        "Music" => "music",
        "Pictures" => "image",
        "Videos" => "video-camera",
        "Applications" => "grid",
        _ => "folder",
    }
}

struct Drawing<'a> {
    look: &'a Look,
    current: &'a Path,
    out: Vec<Side>,
    targets: Vec<Target>,
}

impl Drawing<'_> {
    fn heading(&self, ui: &mut Ui, text: &'static str) {
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            ui.label(
                egui::RichText::new(tr(text))
                    .font(self.look.strong(11.0))
                    .color(self.look.faint()),
            );
        });
        ui.add_space(2.0);
    }

    fn row(&mut self, ui: &mut Ui, icon: &str, label: &str, selected: bool) -> Response {
        widgets::row(ui, self.look, icon, label, "", selected)
    }

    /// A place that is a folder: it opens, takes drops and a middle click opens it in a tab.
    fn place(&mut self, ui: &mut Ui, icon: &str, label: &str, path: &Path) -> Response {
        let response = self.row(ui, icon, label, self.current == path);
        if response.clicked() {
            self.out.push(Side::Go(path.to_path_buf()));
        }
        if response.middle_clicked() {
            self.out.push(Side::NewTab(path.to_path_buf()));
        }
        if !system::is_recent(path) {
            self.targets.push(Target {
                rect: response.rect.intersect(ui.clip_rect()),
                into: path.to_path_buf(),
            });
        }
        response
    }

    /// A small button at the end of a row, over it.
    fn end_button(&self, ui: &mut Ui, row: &Response, icon: Option<&str>, label: &str) -> bool {
        let area = Rect::from_center_size(
            egui::pos2(row.rect.right() - 16.0, row.rect.center().y),
            vec2(24.0, 24.0),
        );
        let response = ui.interact(area, row.id.with("end"), Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
        if response.hovered() {
            ui.painter().rect_filled(
                area,
                CornerRadius::same(7),
                self.look.color(self.look.palette.control_bg_hover),
            );
        }
        let ink = if response.hovered() {
            self.look.ink()
        } else {
            self.look.faint()
        };
        match icon {
            Some(icon) => widgets::icon(ui, area.shrink(6.0), icon, ink),
            None => eject_mark(ui, area.center(), ink),
        }
        response.on_hover_text(label).clicked()
    }

    /// A place that is not there yet: dimmed, and a click brings it.
    fn offline(&mut self, ui: &mut Ui, icon: &str, label: &str, hint: &'static str) -> bool {
        ui.scope(|ui| {
            ui.multiply_opacity(0.6);
            self.row(ui, icon, label, false)
        })
        .inner
        .on_hover_text(tr(hint))
        .clicked()
    }
}

/// The eject mark: a triangle over a bar.
fn eject_mark(ui: &Ui, center: egui::Pos2, ink: egui::Color32) {
    let painter = ui.painter();
    painter.add(egui::Shape::convex_polygon(
        vec![
            center + vec2(0.0, -6.0),
            center + vec2(6.0, 1.0),
            center + vec2(-6.0, 1.0),
        ],
        ink,
        egui::Stroke::NONE,
    ));
    painter.rect_filled(
        Rect::from_center_size(center + vec2(0.0, 4.5), vec2(12.0, 2.0)),
        CornerRadius::same(1),
        ink,
    );
}

/// What the window knows that the sidebar shows.
pub struct Shown<'a> {
    pub title: &'a str,
    pub places: &'a Places,
    pub devices: &'a [Device],
    pub current: &'a Path,
    pub show_root: bool,
    /// A file is being chosen: there is no trash to choose from.
    pub choosing: bool,
}

/// Draws the sidebar and says what was asked of it, and where drops can land.
pub fn show(ui: &mut Ui, look: &Look, shown: &Shown) -> (Vec<Side>, Vec<Target>) {
    let mut draw = Drawing {
        look,
        current: shown.current,
        out: Vec::new(),
        targets: Vec::new(),
    };
    let places = shown.places;
    egui::ScrollArea::vertical()
        .id_salt("places")
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new(shown.title)
                        .font(look.strong(14.0))
                        .color(look.ink()),
                );
            });
            ui.add_space(4.0);
            draw.place(ui, "clock", tr("Recent"), Path::new(system::RECENT));
            for place in &places.standard {
                draw.place(ui, icon_of(place.title), tr(place.title), &place.path);
            }
            if !shown.choosing {
                let icon = if places.trash_full {
                    "archive"
                } else {
                    "delete"
                };
                draw.place(ui, icon, tr("Trash"), Path::new(system::TRASH));
            }
            if !places.pinned.is_empty() {
                draw.heading(ui, "Favorites");
            }
            for (bookmark, cloud) in &places.pinned {
                let icon = if *cloud { "cloud" } else { "star" };
                let row = draw.place(ui, icon, &bookmark.label, &bookmark.path);
                if draw.end_button(ui, &row, Some("close"), tr("Remove from Favorites")) {
                    draw.out.push(Side::Unpin(bookmark.path.clone()));
                }
            }
            devices(ui, &mut draw, shown);
            network(ui, &mut draw, shown);
            clouds(ui, &mut draw, places);
        });
    (draw.out, draw.targets)
}

fn devices(ui: &mut Ui, draw: &mut Drawing, shown: &Shown) {
    let drives: Vec<&Device> = shown.devices.iter().filter(|d| !d.network).collect();
    if drives.is_empty() && !shown.show_root {
        return;
    }
    draw.heading(ui, "Devices");
    if shown.show_root {
        draw.place(ui, "drive", "/", Path::new("/"));
    }
    for device in drives {
        match (&device.path, &device.volume) {
            (Some(path), _) => {
                let row = draw.place(ui, "drive", &device.name, path);
                if device.ejectable && draw.end_button(ui, &row, None, tr("Eject")) {
                    draw.out.push(Side::Eject(path.clone()));
                }
            }
            (None, Some(volume)) => {
                if draw.offline(ui, "drive", &device.name, "Not mounted. Click to mount") {
                    draw.out.push(Side::Mount(volume.clone()));
                }
            }
            (None, None) => {}
        }
    }
}

fn network(ui: &mut Ui, draw: &mut Drawing, shown: &Shown) {
    draw.heading(ui, "Network");
    let mut mounted = Vec::new();
    for device in shown.devices.iter().filter(|d| d.network) {
        if let Some(uri) = &device.uri {
            mounted.push(uri.trim_end_matches('/'));
        }
        let Some(path) = &device.path else { continue };
        let row = draw.place(ui, "network", &device.name, path);
        if device.ejectable && draw.end_button(ui, &row, None, tr("Eject")) {
            draw.out.push(Side::Eject(path.clone()));
        }
    }
    for uri in &shown.places.servers {
        if mounted.contains(&uri.trim_end_matches('/')) {
            continue;
        }
        if draw.offline(
            ui,
            "network",
            &servers::label(uri),
            "Not connected. Click to connect",
        ) {
            draw.out.push(Side::Server(uri.clone()));
        }
    }
    if draw.row(ui, "plus", tr("Add server…"), false).clicked() {
        draw.out.push(Side::AskServer);
    }
}

fn clouds(ui: &mut Ui, draw: &mut Drawing, places: &Places) {
    if places.clouds.is_empty() {
        return;
    }
    draw.heading(ui, "Cloud");
    let home = system::home();
    for (account, &mounted) in places.clouds.iter().zip(&places.mounted) {
        let point = account.mount_point(&home);
        if mounted {
            let row = draw.row(ui, "cloud", &account.name, draw.current == point);
            if draw.end_button(ui, &row, None, tr("Disconnect")) {
                draw.out.push(Side::Disconnect(account.clone()));
            } else if row.clicked() {
                draw.out.push(Side::Cloud(account.clone()));
            }
            draw.targets.push(Target {
                rect: row.rect.intersect(ui.clip_rect()),
                into: point,
            });
        } else if draw.offline(
            ui,
            "cloud",
            &account.name,
            "Not connected. Click to connect",
        ) {
            draw.out.push(Side::Cloud(account.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_standard_place_has_an_icon_of_its_own() {
        for title in [
            "Home",
            "Desktop",
            "Documents",
            "Downloads",
            "Music",
            "Pictures",
        ] {
            assert_ne!(icon_of(title), "folder", "{title}");
            assert!(
                nodalix_nui::ndl::icons::get(icon_of(title)).is_some(),
                "{title}"
            );
        }
    }
}
