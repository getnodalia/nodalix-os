//! Notifications: banners, the lock screen and, for each app that has sent one, whether it may.

use gio::prelude::*;
use nodalix_nui::theme::Look;
use nodalix_nui::ui::{self, vec2, Sense, Ui};
use nodalix_nui::widgets;

use crate::app::{Cx, Page};
use crate::gs::{self, Gs};
use crate::i18n::tr;
use crate::kit;

const SCHEMA: &str = "org.gnome.desktop.notifications";
const APP_SCHEMA: &str = "org.gnome.desktop.notifications.application";

/// What an app that may notify can be told to do.
const OPTIONS: [(&str, &str); 5] = [
    ("show-banners", "Show banners"),
    ("enable-sound-alerts", "Play sounds"),
    ("show-in-lock-screen", "Show on the lock screen"),
    (
        "details-in-lock-screen",
        "Show the details on the lock screen",
    ),
    ("force-expanded", "Always show the whole message"),
];

struct App {
    name: String,
    /// A themed name or a file.
    icon: String,
    settings: Gs,
}

/// The apps that have sent a notification. An app that is no longer installed is left out: its
/// entry is stale.
fn apps(main: &Gs) -> Vec<App> {
    let installed: std::collections::HashMap<String, gio::AppInfo> = gio::AppInfo::all()
        .into_iter()
        .filter_map(|app| Some((app.id()?.to_string(), app)))
        .collect();
    let mut apps = Vec::new();
    if !main.has("application-children") {
        return apps;
    }
    for child in main.settings().strv("application-children") {
        let path = format!("/org/gnome/desktop/notifications/application/{child}/");
        let Some(settings) = gs::open_path(APP_SCHEMA, &path) else {
            continue;
        };
        if !settings.has("application-id") || !settings.has("enable") {
            continue;
        }
        let id = settings.settings().string("application-id");
        let Some(info) = installed.get(id.as_str()) else {
            continue;
        };
        apps.push(App {
            name: info.name().to_string(),
            icon: super::applications::icon_name(info),
            settings,
        });
    }
    apps.sort_by_key(|app| app.name.to_lowercase());
    apps
}

/// A switch bound to a boolean key, when the key is there.
fn key_switch(ui: &mut Ui, look: &Look, settings: &Gs, key: &str, label: &str, inverted: bool) {
    if !settings.has(key) {
        return;
    }
    let settings = settings.settings();
    ui.add_enabled_ui(settings.is_writable(key), |ui| {
        let on = settings.boolean(key) != inverted;
        if let Some(on) = kit::switch(ui, look, on, label) {
            let _ = settings.set_boolean(key, on != inverted);
        }
    });
}

pub struct Notifications {
    main: Option<Gs>,
    apps: Vec<App>,
}

impl Notifications {
    pub fn new() -> Self {
        let main = gs::open(SCHEMA);
        let apps = main.as_ref().map(apps).unwrap_or_default();
        Self { main, apps }
    }
}

impl Page for Notifications {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look = cx.look;
        let Some(main) = &self.main else {
            gs::nothing(ui, look, &[]);
            return;
        };
        if main.has("show-banners") {
            kit::group(ui, look, "", "", |rows| {
                // Do Not Disturb is the banners switched off: the desktop has no separate
                // setting.
                rows.row(
                    "bell",
                    tr("Do not disturb"),
                    tr("Hide the banners; notifications still wait in the list"),
                    |ui| key_switch(ui, look, main, "show-banners", tr("Do not disturb"), true),
                );
                if main.has("show-in-lock-screen") {
                    let name = tr("Notifications on the lock screen");
                    rows.row("lock", name, "", |ui| {
                        key_switch(ui, look, main, "show-in-lock-screen", name, false);
                    });
                }
            });
        }
        let icons = &mut cx.parts.icons;
        kit::group(
            ui,
            look,
            tr("Apps"),
            tr("Choose which apps may notify you."),
            |rows| {
                if self.apps.is_empty() {
                    rows.row(
                        "",
                        tr("No app has sent a notification yet"),
                        tr("Apps appear here the first time they notify you"),
                        |_| {},
                    );
                }
                for app in &self.apps {
                    let ui = rows.next();
                    let full = ui.available_width();
                    ui.allocate_ui_with_layout(
                        vec2(full, look.size(48.0)),
                        ui::Layout::right_to_left(ui::Align::Center),
                        |ui| {
                            ui.set_min_height(look.size(48.0));
                            ui.add_space(14.0);
                            let allow = format!("{}: {}", tr("Allow"), app.name);
                            key_switch(ui, look, &app.settings, "enable", &allow, false);
                            // The options only matter while the app may notify at all.
                            let on = app.settings.boolean("enable").unwrap_or(false);
                            ui.add_enabled_ui(on, |ui| {
                                let what = format!("{}: {}", tr("What this app may do"), app.name);
                                let more = widgets::icon_button(ui, look, "settings", &what);
                                ui::Popup::menu(&more)
                                    .close_behavior(ui::PopupCloseBehavior::CloseOnClickOutside)
                                    .show(|ui| {
                                        ui.set_width(look.size(290.0));
                                        for (key, label) in OPTIONS {
                                            if !app.settings.has(key) {
                                                continue;
                                            }
                                            kit::row(ui, look, "", tr(label), "", |ui| {
                                                key_switch(
                                                    ui,
                                                    look,
                                                    &app.settings,
                                                    key,
                                                    tr(label),
                                                    false,
                                                );
                                            });
                                        }
                                    });
                            });
                            ui.with_layout(ui::Layout::left_to_right(ui::Align::Center), |ui| {
                                ui.add_space(14.0);
                                let (rect, _) =
                                    ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                                if !icons.paint(ui, rect, &app.icon) {
                                    widgets::icon(ui, rect, "window", look.quiet());
                                }
                                ui.add_space(4.0);
                                ui.add(
                                    ui::Label::new(
                                        ui::RichText::new(&app.name)
                                            .font(look.regular(13.5))
                                            .color(look.ink()),
                                    )
                                    .truncate(),
                                );
                            });
                        },
                    );
                }
            },
        );
    }
}
