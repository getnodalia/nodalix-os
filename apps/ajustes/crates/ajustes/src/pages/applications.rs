//! Apps: which application opens each kind of file or link, and the apps that are installed.

use ajustes_core::apps::{Default as Kind, DEFAULTS};
use gio::prelude::*;
use nodalix_nui::ui::Ui;
use nodalix_nui::widgets;

use crate::app::{Cx, Page};
use crate::i18n::tr;
use crate::kit;

/// The name of the application's icon in the theme, or the file that holds it.
pub fn icon_name(app: &gio::AppInfo) -> String {
    let Some(icon) = app.icon() else {
        return "application-x-executable".to_owned();
    };
    if let Some(themed) = icon.downcast_ref::<gio::ThemedIcon>() {
        if let Some(name) = themed.names().first() {
            return name.to_string();
        }
    }
    icon.downcast_ref::<gio::FileIcon>()
        .and_then(|i| i.file().path())
        .map_or_else(
            || "application-x-executable".to_owned(),
            |path| path.to_string_lossy().into_owned(),
        )
}

fn kind_icon(kind: &str) -> &'static str {
    match kind {
        "Web" => "globe",
        "Mail" => "mail",
        "Calendar" => "calendar",
        "Music" => "music",
        "Video" => "video-camera",
        "Photos" => "image",
        "Documents" => "file-text",
        "Text" => "text",
        "Files" => "folder",
        _ => "grid",
    }
}

/// The apps that can open `content_type`, one per id, in the order GIO lists them.
fn candidates(content_type: &str) -> Vec<gio::AppInfo> {
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for app in gio::AppInfo::all_for_type(content_type) {
        let Some(id) = app.id() else { continue };
        if seen.contains(&id) {
            continue;
        }
        seen.push(id);
        out.push(app);
    }
    out
}

/// One kind of thing and the applications that can open it.
struct Choice {
    kind: &'static Kind,
    apps: Vec<gio::AppInfo>,
    current: Option<usize>,
}

/// Which of `apps` opens the kind now.
fn current(kind: &Kind, apps: &[gio::AppInfo]) -> Option<usize> {
    let now = gio::AppInfo::default_for_type(kind.types[0], false).and_then(|d| d.id());
    apps.iter().position(|a| now.is_some() && a.id() == now)
}

pub struct Applications {
    choices: Vec<Choice>,
    installed: Vec<gio::AppInfo>,
}

impl Applications {
    pub fn new() -> Self {
        let choices = DEFAULTS
            .iter()
            .filter_map(|kind| {
                let apps = candidates(kind.types[0]);
                // Nothing installed can open this: a row with no choice would only confuse.
                if apps.is_empty() {
                    return None;
                }
                let current = current(kind, &apps);
                Some(Choice {
                    kind,
                    apps,
                    current,
                })
            })
            .collect();
        let mut installed: Vec<gio::AppInfo> = gio::AppInfo::all()
            .into_iter()
            .filter(|a| a.should_show())
            .collect();
        installed.sort_by_key(|a| a.name().to_lowercase());
        Self { choices, installed }
    }
}

impl Page for Applications {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look = cx.look;
        if !self.choices.is_empty() {
            let choices = &mut self.choices;
            kit::group(ui, look, tr("Default apps"), "", |rows| {
                for choice in choices {
                    let names: Vec<String> =
                        choice.apps.iter().map(|a| a.name().to_string()).collect();
                    let names: Vec<&str> = names.iter().map(String::as_str).collect();
                    let kind = choice.kind;
                    rows.row(kind_icon(kind.title), tr(kind.title), "", |ui| {
                        let picked = kit::pick(
                            ui,
                            look,
                            kind.title,
                            tr(kind.title),
                            &names,
                            choice.current,
                            260.0,
                        );
                        let Some(app) = picked.and_then(|at| choice.apps.get(at)) else {
                            return;
                        };
                        // A type that is refused (a read-only mimeapps.list, say) leaves the
                        // row showing what is stored.
                        let _ = kind
                            .types
                            .iter()
                            .all(|t| app.set_as_default_for_type(t).is_ok());
                        choice.current = current(kind, &choice.apps);
                    });
                }
            });
        }
        if self.installed.is_empty() {
            return;
        }
        let icons = &mut cx.parts.icons;
        let installed = &self.installed;
        kit::group(ui, look, tr("Installed apps"), "", |rows| {
            for app in installed {
                let description = app.description().unwrap_or_default();
                let clicked = rows
                    .link_art(
                        |ui, rect| {
                            if !icons.paint(ui, rect, &icon_name(app)) {
                                widgets::icon(ui, rect.shrink(4.0), "window", look.quiet());
                            }
                        },
                        &app.name(),
                        &description,
                    )
                    .clicked();
                if clicked {
                    // A launch that fails (a broken Exec=) has no one to tell here; the Store
                    // and the shell show their own errors for the same file.
                    let _ = app.launch(&[], None::<&gio::AppLaunchContext>);
                }
            }
        });
    }
}
