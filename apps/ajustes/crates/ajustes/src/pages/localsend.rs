//! LocalSend, a client of the session service `com.nodalix.Settings` like Updates. The service
//! keeps the settings of the GLocalSend extension and asks the running LocalSend for its devices;
//! Files and the quick settings share the same state, so this page only shows it and changes it
//! through the service.

use ajustes_core::localsend::{self as ls, Device, LocalSendState};
use gio::prelude::*;
use glib::variant::ToVariant;
use nodalix_nui::theme::{focus_ring, Look};
use nodalix_nui::ui::{self, vec2, Sense, Ui, WidgetInfo};
use nodalix_nui::Reply;

use crate::app::{Cx, Page};
use crate::bg::{Bg, Every, Live};
use crate::i18n::tr;
use crate::kit;

const BUS: &str = "com.nodalix.Settings";
const PATH: &str = "/com/nodalix/Settings";
const INTERFACE: &str = "com.nodalix.Settings1";
/// Devices come and go on the network and nothing signals it, so the page asks again.
const POLL_SECONDS: f64 = 3.0;

#[derive(Default)]
struct State {
    read: Option<LocalSendState>,
    /// Why there is no state to show.
    problem: Option<String>,
}

async fn service() -> Result<gio::DBusProxy, glib::Error> {
    gio::DBusProxy::for_bus_future(
        gio::BusType::Session,
        gio::DBusProxyFlags::DO_NOT_LOAD_PROPERTIES,
        None,
        BUS,
        PATH,
        INTERFACE,
    )
    .await
}

async fn fetch(live: &Live<State>) {
    let result = async {
        let reply = service()
            .await
            .map_err(|e| e.to_string())?
            .call_future("GetLocalSend", None, gio::DBusCallFlags::NONE, 3_000)
            .await
            .map_err(|e| e.to_string())?;
        let json = reply
            .child_value(0)
            .str()
            .map(str::to_owned)
            .unwrap_or_default();
        LocalSendState::parse(&json).map_err(|e| e.to_string())
    }
    .await;
    live.set(|s| match result {
        Ok(state) => {
            s.read = Some(state);
            s.problem = None;
        }
        Err(error) => {
            eprintln!("com.nodalix.Settings: {error}");
            s.problem = Some(error);
        }
    });
}

fn call(live: &Live<State>, method: &'static str, args: Option<glib::Variant>) {
    live.run(move |live| async move {
        let Ok(proxy) = service().await else {
            return;
        };
        if let Err(mut error) = proxy
            .call_future(method, args.as_ref(), gio::DBusCallFlags::NONE, 3_000)
            .await
        {
            // The service words its own refusals ("Elige una carpeta de recepción existente").
            gio::DBusError::strip_remote_error(&mut error);
            live.bg.toast(error.message().to_string());
        }
        fetch(&live).await;
    });
}

fn set_option(live: &Live<State>, key: &str, json: &str) {
    call(live, "SetLocalSendOption", Some((key, json).to_variant()));
}

/// A star that says whether a device is a favourite.
fn star(ui: &mut Ui, look: &Look, on: bool, label: &str) -> ui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(ui::Role::Button, true, on, label));
    let center = rect.center() + vec2(0.0, 0.5);
    let ink = if on {
        look.color(look.palette.accent_default)
    } else {
        look.quiet()
    };
    kit::star_shape(ui.painter(), center, 9.0, ink, on);
    if response.has_focus() {
        ui.painter().circle_stroke(center, 13.0, focus_ring(look));
    }
    response.on_hover_text(label)
}

fn phone(device: &Device) -> bool {
    device.model.as_deref().is_some_and(|m| {
        ["iphone", "android", "phone", "mobile"]
            .iter()
            .any(|p| m.to_lowercase().contains(p))
    })
}

pub struct LocalSend {
    state: Live<State>,
    every: Every,
    /// What is in the name field.
    alias: String,
    /// The stored name the field was last filled with.
    saved_alias: String,
    /// This computer's name, shown until the service answers.
    host: String,
}

impl LocalSend {
    pub fn new(bg: &Bg) -> Self {
        let host = std::fs::read_to_string("/proc/sys/kernel/hostname")
            .map(|h| h.trim().to_string())
            .unwrap_or_default();
        Self {
            state: Live::new(bg, State::default()),
            every: Every::default(),
            alias: host.clone(),
            saved_alias: String::new(),
            host,
        }
    }
}

impl Page for LocalSend {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look_of = cx.look;
        if self.every.due(ui.ctx(), POLL_SECONDS) {
            self.state.refresh(|live| async move { fetch(&live).await });
        }
        let (read, problem) = {
            let state = self.state.get();
            (state.read.clone(), state.problem.clone())
        };
        let status = match (&problem, &read) {
            (Some(problem), _) => problem.clone(),
            (None, Some(state)) => state.message.clone(),
            (None, None) => tr("Connecting to LocalSend…").to_string(),
        };
        let ready = read.as_ref().is_some_and(|s| s.ready);
        let enabled = read.as_ref().is_some_and(|s| s.enabled);
        kit::group(ui, look_of, tr("Share files"), "", |rows| {
            rows.row("share", &status, "", |_| {});
            if let Some(on) = kit::switch_row(rows, "", tr("LocalSend is on"), "", enabled, ready) {
                call(&self.state, "SetLocalSendEnabled", Some((on,).to_variant()));
            }
        });
        let can_search = read.as_ref().is_some_and(LocalSendState::can_search);
        ui.add_enabled_ui(can_search, |ui| {
            if kit::button(ui, look_of, tr("Search for devices")).clicked() {
                call(&self.state, "RefreshLocalSend", None);
            }
        });

        // The whole group is off while GLocalSend is missing.
        let installed = read.as_ref().is_some_and(|s| s.installed);
        let config = read
            .as_ref()
            .filter(|s| s.installed)
            .map(|s| s.config.clone());
        if let Some(config) = &config {
            // Do not overwrite a name that is being typed.
            if self.saved_alias != config.alias {
                self.saved_alias.clone_from(&config.alias);
                self.alias.clone_from(&config.alias);
            }
        } else if self.saved_alias.is_empty() && self.alias.is_empty() {
            self.alias.clone_from(&self.host);
        }
        let config = config.unwrap_or_default();
        let changed = installed && self.alias != self.saved_alias;
        let mut choose = false;
        let mut apply = false;
        let alias = &mut self.alias;
        ui.add_enabled_ui(installed, |ui| {
            kit::group(ui, look_of, tr("Configuration"), "", |rows| {
                rows.row("monitor", tr("Name of this computer"), "", |ui| {
                    ui.add_enabled_ui(changed, |ui| {
                        apply = kit::button(ui, look_of, tr("Apply")).clicked();
                    });
                    let field = kit::entry(ui, look_of, alias, tr("Name of this computer"), false);
                    apply |= changed
                        && field.lost_focus()
                        && ui.input(|i| i.key_pressed(ui::Key::Enter));
                });
                rows.row(
                    "folder",
                    tr("Receiving folder"),
                    &config.download_folder,
                    |ui| choose = kit::button(ui, look_of, tr("Choose…")).clicked(),
                );
                for (icon, title, note, on, key) in [
                    (
                        "run",
                        tr("Start when I sign in"),
                        "",
                        config.start_on_login,
                        ls::KEY_START_ON_LOGIN,
                    ),
                    (
                        "clock",
                        tr("Switch off automatically"),
                        tr("Turn this off to keep LocalSend on all the time"),
                        config.auto_disable,
                        ls::KEY_AUTO_DISABLE,
                    ),
                    (
                        "check",
                        tr("Accept files automatically"),
                        tr("Devices on your network can send without confirmation"),
                        config.auto_accept,
                        ls::KEY_AUTO_ACCEPT,
                    ),
                ] {
                    if let Some(on) = kit::switch_row(rows, icon, title, note, on, true) {
                        set_option(&self.state, key, if on { "true" } else { "false" });
                    }
                }
                rows.row("clock", tr("Minutes before switching off"), "", |ui| {
                    ui.add_enabled_ui(config.auto_disable, |ui| {
                        let minutes = config
                            .auto_disable_minutes
                            .clamp(*ls::MINUTES.start(), *ls::MINUTES.end());
                        let range = (
                            f64::from(*ls::MINUTES.start()),
                            f64::from(*ls::MINUTES.end()),
                            1.0,
                        );
                        if let Some(new) = kit::spin(
                            ui,
                            look_of,
                            tr("Minutes before switching off"),
                            f64::from(minutes),
                            range,
                        ) {
                            set_option(
                                &self.state,
                                ls::KEY_AUTO_DISABLE_MINUTES,
                                &(new.round() as u32).to_string(),
                            );
                        }
                    });
                });
            });
        });
        if apply {
            set_option(&self.state, ls::KEY_ALIAS, &ls::json_string(&self.alias));
        }
        if choose {
            cx.choose_folder(
                tr("Receiving folder for LocalSend"),
                std::path::Path::new(&config.download_folder),
            );
        }

        let devices = read.map(|s| s.devices).unwrap_or_default();
        kit::group(
            ui,
            look_of,
            tr("Nearby devices"),
            tr("Star your favourites. They also come first in the file manager."),
            |rows| {
                for device in &devices {
                    let icon = if phone(device) { "link" } else { "monitor" };
                    let model = device.model.as_deref().unwrap_or("");
                    rows.row(icon, &device.alias, model, |ui| {
                        let label = format!("{}: {}", tr("Favourite device"), device.alias);
                        if star(ui, look_of, device.favorite, &label).clicked() {
                            call(
                                &self.state,
                                "SetLocalSendFavorite",
                                Some((device.fingerprint.as_str(), !device.favorite).to_variant()),
                            );
                        }
                    });
                }
            },
        );
    }

    fn reply(&mut self, reply: Reply, _cx: &mut Cx<'_>) {
        match reply {
            Reply::Folder(Some(folder)) => {
                if let Some(path) = folder.to_str() {
                    set_option(&self.state, ls::KEY_DOWNLOAD_FOLDER, &ls::json_string(path));
                }
            }
            Reply::Failed(_, why) => self.state.bg.toast(why),
            _ => {}
        }
    }
}
