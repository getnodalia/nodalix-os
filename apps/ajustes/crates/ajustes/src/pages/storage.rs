//! Storage: how full the disk is, what fills it (applications, documents, music, pictures and
//! videos, downloads, development files) and the biggest items of each, which can be shown in the
//! file manager or removed. Measuring is the storage helper's job (it needs a walk of the home
//! folder), so it runs in the background and the page shows the figures when they arrive.

use std::collections::HashSet;

use ajustes_core::storage::{Item, Report, CATEGORIES};
use monitor_core::format_bytes;
use nodalix_nui::theme::Look;
use nodalix_nui::ui::{self, Ui};

use crate::app::{Cx, Page};
use crate::bg::{Bg, Live};
use crate::cmd::capture;
use crate::i18n::tr;
use crate::kit;

const HELPER: &str = "/usr/lib/nodalix/storage-manager";
/// How many items of a kind are listed before "Show all".
const SHORT: usize = 6;

/// The helper's path; a test can point it at a stand-in.
fn helper() -> String {
    std::env::var("NODALIX_STORAGE_HELPER").unwrap_or_else(|_| HELPER.to_owned())
}

fn title_of(key: &str) -> &'static str {
    match key {
        "apps" => tr("Applications"),
        "documents" => tr("Documents"),
        "music" => tr("Music"),
        "media" => tr("Pictures and videos"),
        "downloads" => tr("Downloads"),
        _ => tr("Development"),
    }
}

fn icon_of(key: &str) -> &'static str {
    match key {
        "apps" => "grid",
        "documents" => "file-text",
        "music" => "music",
        "media" => "image",
        "downloads" => "arrow-down",
        "development" => "code",
        _ => "disc",
    }
}

fn size_text(size: Option<u64>) -> String {
    size.map_or_else(|| tr("Unknown").to_owned(), format_bytes)
}

/// The size of a part of the disk and how much of it that is.
fn share(ui: &mut Ui, look: &Look, size: u64, used: u64) {
    kit::bar(ui, look, size as f64 / used as f64, 180.0);
    kit::value(ui, look, &size_text(Some(size)));
}

#[derive(Default)]
struct State {
    report: Option<Report>,
    status: Option<&'static str>,
    scanning: bool,
}

async fn measure(live: &Live<State>) {
    let helper = helper();
    let output = capture(&[&helper, "scan"], None).await;
    let report = output.ok.then(|| Report::parse(&output.out));
    live.set(|s| {
        s.scanning = false;
        s.status = None;
        match report {
            Some(Ok(report)) => s.report = Some(report),
            Some(Err(_)) => s.status = Some("The storage tool gave no answer"),
            None => s.status = Some("The storage tool is not available"),
        }
    });
}

fn scan(live: &Live<State>) {
    if live.get().scanning {
        return;
    }
    live.set(|s| {
        s.scanning = true;
        s.status = Some("Measuring…");
    });
    live.run(|live| async move { measure(&live).await });
}

fn remove(live: &Live<State>, item: Item, is_app: bool) {
    live.run(move |live| async move {
        let helper = helper();
        let (action, target) = if is_app {
            ("trash-app", item.id.as_str())
        } else {
            ("trash-file", item.path.as_str())
        };
        let output = capture(&[&helper, action, target], None).await;
        if output.ok {
            live.bg.toast(tr(if is_app {
                "Application removed"
            } else {
                "Moved to the trash"
            }));
        } else {
            let first = output.err.lines().next().unwrap_or_default().trim();
            live.bg.toast(if first.is_empty() {
                tr("It could not be removed").to_owned()
            } else {
                first.to_owned()
            });
        }
        live.set(|s| {
            s.scanning = true;
            s.status = Some("Measuring…");
        });
        measure(&live).await;
    });
}

pub struct Storage {
    state: Live<State>,
    expanded: HashSet<&'static str>,
    /// Measuring walks the home folder, so it starts when the page is first shown.
    started: bool,
}

impl Storage {
    pub fn new(bg: &Bg) -> Self {
        Self {
            state: Live::new(bg, State::default()),
            expanded: HashSet::new(),
            started: false,
        }
    }

    fn items(
        &mut self,
        ui: &mut Ui,
        cx: &mut Cx<'_>,
        report: &Report,
        key: &'static str,
    ) -> Option<Item> {
        let look = cx.look;
        let items = report.items(key);
        if items.is_empty() {
            return None;
        }
        let heading = format!("{} · {}", title_of(key), format_bytes(report.total(key)));
        let all = self.expanded.contains(key);
        let shown = if all { items.len() } else { SHORT };
        let is_app = key == "apps";
        let mut asked = None;
        let mut toggle = false;
        let icons = &mut cx.parts.icons;
        let desktop = cx.desktop;
        kit::group(ui, look, &heading, "", |rows| {
            for item in items.iter().take(shown) {
                rows.row_art(
                    |ui, rect| {
                        if item.icon.is_empty() || !icons.paint(ui, rect, &item.icon) {
                            nodalix_nui::widgets::icon(
                                ui,
                                rect.shrink(4.0),
                                icon_of(key),
                                look.quiet(),
                            );
                        }
                    },
                    &item.name,
                    &item.detail,
                    |ui| {
                        let label = tr(if is_app {
                            "Remove"
                        } else {
                            "Move to the trash"
                        });
                        let name = format!("{label}: {}", item.name);
                        if kit::icon_button(ui, look, "delete", &name).clicked() {
                            asked = Some(item.clone());
                        }
                        if !item.path.is_empty() {
                            let name = format!("{}: {}", tr("Show in the file manager"), item.name);
                            if kit::icon_button(ui, look, "folder", &name).clicked() {
                                desktop.reveal(std::path::Path::new(&item.path));
                            }
                        }
                        kit::value(ui, look, &size_text(item.size));
                    },
                );
            }
            if items.len() > SHORT {
                let label = tr(if all { "Show fewer" } else { "Show all" });
                let icon = if all { "chevron-up" } else { "chevron-down" };
                toggle = rows.link(icon, label, "").clicked();
            }
        });
        if toggle && !self.expanded.remove(key) {
            self.expanded.insert(key);
        }
        asked
    }
}

impl Page for Storage {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look = cx.look;
        if !std::mem::replace(&mut self.started, true) {
            scan(&self.state);
        }
        let (report, status, scanning) = {
            let state = self.state.get();
            (state.report.clone(), state.status, state.scanning)
        };
        let title = report.as_ref().map_or_else(
            || tr("Disk").to_owned(),
            |r| {
                format!(
                    "{} {} {}",
                    format_bytes(r.volume.used),
                    tr("used of"),
                    format_bytes(r.volume.total)
                )
            },
        );
        let subtitle = match (status, &report) {
            (Some(status), _) => tr(status).to_owned(),
            (None, Some(r)) => format!("{} {}", format_bytes(r.volume.free), tr("free")),
            (None, None) => String::new(),
        };
        let mut again = false;
        kit::group(ui, look, "", "", |rows| {
            rows.row("database", &title, &subtitle, |ui| {
                ui.add_enabled_ui(!scanning, |ui| {
                    again = kit::icon_button(ui, look, "refresh", tr("Measure again")).clicked();
                });
                if let Some(report) = &report {
                    kit::bar(ui, look, report.volume.fraction(), 180.0);
                }
            });
        });
        if again {
            scan(&self.state);
        }
        let Some(report) = report else {
            return;
        };

        let used = report.volume.used.max(1);
        kit::group(ui, look, tr("What is using the space"), "", |rows| {
            for (key, _) in CATEGORIES {
                rows.row(icon_of(key), title_of(key), "", |ui| {
                    share(ui, look, report.total(key), used);
                });
            }
            rows.row("settings", tr("System and other"), "", |ui| {
                share(ui, look, report.other(), used);
            });
        });
        if report.partial {
            ui.add(
                ui::Label::new(
                    ui::RichText::new(tr(
                        "There are so many files that the figures are a minimum.",
                    ))
                    .font(look.regular(12.5))
                    .color(look.quiet()),
                )
                .wrap(),
            );
        }

        let mut asked = None;
        for (key, _) in CATEGORIES {
            if let Some(item) = self.items(ui, cx, &report, key) {
                asked = Some((item, key == "apps"));
            }
        }
        if let Some((item, is_app)) = asked {
            let live = self.state.clone();
            cx.confirm(
                tr(if is_app {
                    "Remove this application?"
                } else {
                    "Move this to the trash?"
                }),
                item.name.clone(),
                tr(if is_app {
                    "Remove"
                } else {
                    "Move to the trash"
                }),
                move || remove(&live, item, is_app),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_text_is_translated() {
        for text in [
            "Storage",
            "Disk",
            "used of",
            "free",
            "Measuring…",
            "Measure again",
            "What is using the space",
            "System and other",
            "Applications",
            "Documents",
            "Music",
            "Pictures and videos",
            "Downloads",
            "Development",
            "Show all",
            "Show fewer",
            "Unknown",
            "Show in the file manager",
            "Move to the trash",
            "Remove",
            "Remove this application?",
            "Move this to the trash?",
            "Application removed",
            "Moved to the trash",
            "It could not be removed",
            "The storage tool is not available",
            "The storage tool gave no answer",
            "There are so many files that the figures are a minimum.",
        ] {
            assert!(crate::i18n::has_translation(text), "{text}");
        }
    }
}
