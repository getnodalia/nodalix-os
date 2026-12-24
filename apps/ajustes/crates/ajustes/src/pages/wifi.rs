//! Wi-Fi, through NetworkManager's D-Bus API: switch the radio, see the networks around, connect
//! to a saved or a new one and disconnect. Enterprise networks (a login, not a password) and
//! forgetting a network are not here yet.

use std::collections::HashMap;

use ajustes_core::network::{self, AccessPoint};
use glib::variant::ToVariant;
use nodalix_nui::theme::Look;
use nodalix_nui::ui::{self, pos2, vec2, CornerRadius, Rect, Sense, Ui, WidgetInfo};

use crate::app::{Cx, Page};
use crate::bg::{Bg, Every, Live};
use crate::bus;
use crate::i18n::tr;
use crate::kit;
use crate::nm::{
    ACCESS_POINT, CONNECTION, DEVICE, DEVICE_TYPE_WIFI, NM, NM_PATH, SETTINGS, SETTINGS_PATH,
    WIRELESS,
};

const POLL_SECONDS: f64 = 5.0;
/// The saved networks change rarely, so they are read again only every this many polls.
const KNOWN_EVERY: u32 = 6;

/// What one look at NetworkManager found.
#[derive(Clone)]
struct Reading {
    enabled: bool,
    /// The Wi-Fi device's object path; none on a machine without one.
    device: Option<String>,
    /// The name of the network the device is on.
    active: Option<String>,
    points: Vec<AccessPoint>,
    /// Saved networks: name to the connection's object path. `None` when not read this time.
    known: Option<HashMap<String, String>>,
}

#[derive(Default)]
struct State {
    /// `None` until the first look ends.
    reading: Option<Result<Reading, String>>,
    known: HashMap<String, String>,
}

async fn read(connection: &gio::DBusConnection, with_known: bool) -> Result<Reading, String> {
    let manager = bus::properties(connection, NM, NM_PATH, NM)
        .await
        .ok_or_else(|| tr("NetworkManager is not available.").to_string())?;
    let enabled = manager
        .get("WirelessEnabled")
        .and_then(|v| v.get::<bool>())
        .unwrap_or(false);

    let devices = bus::call(connection, NM, NM_PATH, NM, "GetDevices", None)
        .await
        .ok()
        .and_then(|r| r.get::<(Vec<glib::variant::ObjectPath>,)>())
        .map(|(d,)| d)
        .unwrap_or_default();
    let mut device = None;
    for path in devices {
        let props = bus::properties(connection, NM, path.as_str(), DEVICE).await;
        let kind = props
            .and_then(|p| p.get("DeviceType").and_then(|v| v.get::<u32>()))
            .unwrap_or(0);
        if kind == DEVICE_TYPE_WIFI {
            device = Some(path.as_str().to_owned());
            break;
        }
    }
    let mut reading = Reading {
        enabled,
        device: device.clone(),
        active: None,
        points: Vec::new(),
        known: None,
    };
    let Some(device) = device else {
        return Ok(reading);
    };

    if enabled {
        let wireless = bus::properties(connection, NM, &device, WIRELESS).await;
        let active_path = wireless
            .as_ref()
            .and_then(|w| w.get("ActiveAccessPoint"))
            .and_then(|v| v.get::<glib::variant::ObjectPath>())
            .map(|p| p.as_str().to_owned())
            .filter(|p| p != "/");
        let paths = bus::call(
            connection,
            NM,
            &device,
            WIRELESS,
            "GetAllAccessPoints",
            None,
        )
        .await
        .ok()
        .and_then(|r| r.get::<(Vec<glib::variant::ObjectPath>,)>())
        .map(|(p,)| p)
        .unwrap_or_default();
        for path in paths {
            let Some(p) = bus::properties(connection, NM, path.as_str(), ACCESS_POINT).await else {
                continue;
            };
            let flag = |name: &str| p.get(name).and_then(|v| v.get::<u32>()).unwrap_or(0);
            let point = AccessPoint {
                path: path.as_str().to_owned(),
                ssid: network::ssid_text(
                    &p.get("Ssid")
                        .and_then(|v| v.get::<Vec<u8>>())
                        .unwrap_or_default(),
                ),
                strength: p.get("Strength").and_then(|v| v.get::<u8>()).unwrap_or(0),
                secured: network::is_secured(flag("Flags"), flag("WpaFlags"), flag("RsnFlags")),
                enterprise: network::is_enterprise(flag("WpaFlags"), flag("RsnFlags")),
            };
            if active_path.as_deref() == Some(path.as_str()) {
                reading.active = Some(point.ssid.clone());
            }
            reading.points.push(point);
        }
    }
    if with_known {
        reading.known = Some(read_known(connection).await);
    }
    Ok(reading)
}

/// The saved Wi-Fi networks by name.
async fn read_known(connection: &gio::DBusConnection) -> HashMap<String, String> {
    let mut known = HashMap::new();
    let paths = bus::call(
        connection,
        NM,
        SETTINGS_PATH,
        SETTINGS,
        "ListConnections",
        None,
    )
    .await
    .ok()
    .and_then(|r| r.get::<(Vec<glib::variant::ObjectPath>,)>())
    .map(|(p,)| p)
    .unwrap_or_default();
    for path in paths {
        let Ok(reply) = bus::call(
            connection,
            NM,
            path.as_str(),
            CONNECTION,
            "GetSettings",
            None,
        )
        .await
        else {
            continue;
        };
        let Some((settings,)) = reply.get::<(HashMap<String, HashMap<String, glib::Variant>>,)>()
        else {
            continue;
        };
        if let Some(ssid) = settings
            .get("802-11-wireless")
            .and_then(|w| w.get("ssid"))
            .and_then(|v| v.get::<Vec<u8>>())
        {
            known.insert(network::ssid_text(&ssid), path.as_str().to_owned());
        }
    }
    known
}

/// The settings of a new connection to `point`, with `password` when it has one.
fn new_connection(point: &AccessPoint, password: Option<&str>) -> glib::Variant {
    let section = |entries: Vec<(&str, glib::Variant)>| -> HashMap<String, glib::Variant> {
        entries
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect()
    };
    let mut settings: HashMap<String, HashMap<String, glib::Variant>> = HashMap::new();
    settings.insert(
        "connection".into(),
        section(vec![
            ("type", "802-11-wireless".to_variant()),
            ("id", point.ssid.to_variant()),
        ]),
    );
    settings.insert(
        "802-11-wireless".into(),
        section(vec![
            ("ssid", point.ssid.as_bytes().to_vec().to_variant()),
            ("mode", "infrastructure".to_variant()),
        ]),
    );
    if let Some(password) = password {
        settings.insert(
            "802-11-wireless-security".into(),
            section(vec![
                ("key-mgmt", "wpa-psk".to_variant()),
                ("psk", password.to_variant()),
            ]),
        );
    }
    settings.to_variant()
}

async fn look(live: &Live<State>, with_known: bool) {
    let result = match bus::system().await {
        Some(connection) => read(&connection, with_known).await,
        None => Err(tr("NetworkManager is not available.").to_string()),
    };
    live.set(|state| {
        if let Ok(reading) = &result {
            if let Some(known) = &reading.known {
                state.known = known.clone();
            }
        }
        state.reading = Some(result);
    });
}

/// Connecting takes a moment: look again soon, and once more after it has had time. A new
/// connection is saved, so the saved ones are read too.
async fn settle(live: &Live<State>) {
    for seconds in [1, 3] {
        glib::timeout_future_seconds(seconds).await;
        look(live, true).await;
    }
}

fn set_radio(live: &Live<State>, on: bool) {
    live.run(move |live| async move {
        let Some(connection) = bus::system().await else {
            return;
        };
        let parameters = (NM, "WirelessEnabled", on.to_variant()).to_variant();
        let result = bus::call(
            &connection,
            NM,
            NM_PATH,
            "org.freedesktop.DBus.Properties",
            "Set",
            Some(&parameters),
        )
        .await;
        if let Err(error) = result {
            live.bg.toast(error.message().to_string());
        }
        look(&live, false).await;
    });
}

fn activate(live: &Live<State>, device: String, saved: String, point: String) {
    live.run(move |live| async move {
        let (Some(connection), Some(device), Some(saved), Some(point)) = (
            bus::system().await,
            bus::object_path(&device),
            bus::object_path(&saved),
            bus::object_path(&point),
        ) else {
            return;
        };
        let parameters = (saved, device, point).to_variant();
        if let Err(error) = bus::call(
            &connection,
            NM,
            NM_PATH,
            NM,
            "ActivateConnection",
            Some(&parameters),
        )
        .await
        {
            live.bg.toast(error.message().to_string());
        }
        settle(&live).await;
    });
}

fn add_and_activate(
    live: &Live<State>,
    device: String,
    point: AccessPoint,
    password: Option<String>,
) {
    live.run(move |live| async move {
        let (Some(connection), Some(device), Some(access_point)) = (
            bus::system().await,
            bus::object_path(&device),
            bus::object_path(&point.path),
        ) else {
            return;
        };
        // A tuple of the three arguments: a variant inside a Rust tuple would be boxed.
        let parameters = glib::Variant::tuple_from_iter([
            new_connection(&point, password.as_deref()),
            device.to_variant(),
            access_point.to_variant(),
        ]);
        if let Err(error) = bus::call(
            &connection,
            NM,
            NM_PATH,
            NM,
            "AddAndActivateConnection",
            Some(&parameters),
        )
        .await
        {
            live.bg.toast(error.message().to_string());
        }
        settle(&live).await;
    });
}

fn disconnect(live: &Live<State>, device: String) {
    live.run(move |live| async move {
        let Some(connection) = bus::system().await else {
            return;
        };
        if let Err(error) = bus::call(&connection, NM, &device, DEVICE, "Disconnect", None).await {
            live.bg.toast(error.message().to_string());
        }
        settle(&live).await;
    });
}

/// How strong a network is, as four bars.
fn signal(ui: &mut Ui, look: &Look, strength: u8) {
    let (rect, response) = ui.allocate_exact_size(vec2(18.0, 14.0), Sense::hover());
    let label = format!("{} {strength}%", tr("Signal"));
    response.widget_info(|| WidgetInfo::labeled(ui::Role::Image, true, label.as_str()));
    let lit = 1 + usize::from(strength.min(100)) * 3 / 100;
    for bar in 0..4 {
        let height = 4.0 + bar as f32 * 3.0;
        let left = rect.left() + bar as f32 * 5.0;
        let ink = if bar < lit {
            look.ink()
        } else {
            look.color(look.palette.border_subtle)
        };
        ui.painter().rect_filled(
            Rect::from_min_max(
                pos2(left, rect.bottom() - height),
                pos2(left + 3.0, rect.bottom()),
            ),
            CornerRadius::same(1),
            ink,
        );
    }
}

/// The password being typed for a network.
struct Prompt {
    point: AccessPoint,
    password: String,
    /// The field takes the keyboard when it appears.
    fresh: bool,
}

pub struct Wifi {
    state: Live<State>,
    every: Every,
    polls: u32,
    prompt: Option<Prompt>,
}

impl Wifi {
    pub fn new(bg: &Bg) -> Self {
        Self {
            state: Live::new(bg, State::default()),
            every: Every::default(),
            polls: 0,
            prompt: None,
        }
    }

    /// The card where the password of a new network is typed.
    fn prompt(&mut self, ui: &mut Ui, look_of: &Look, device: &str) {
        let Some(prompt) = &mut self.prompt else {
            return;
        };
        let title = format!("{} {}", tr("Password for"), prompt.point.ssid);
        let (mut connect, mut cancel) = (false, false);
        kit::group(ui, look_of, "", "", |rows| {
            rows.row("lock", &title, "", |ui| {
                let field = kit::entry(ui, look_of, &mut prompt.password, tr("Password"), true);
                if std::mem::take(&mut prompt.fresh) {
                    field.request_focus();
                }
                connect = field.lost_focus() && ui.input(|i| i.key_pressed(ui::Key::Enter));
            });
            rows.row("", "", "", |ui| {
                let ready = network::password_is_valid(&prompt.password);
                ui.add_enabled_ui(ready, |ui| {
                    connect |= kit::primary(ui, look_of, tr("Connect")).clicked();
                });
                cancel = kit::button(ui, look_of, tr("Cancel")).clicked();
            });
        });
        if connect && network::password_is_valid(&prompt.password) {
            add_and_activate(
                &self.state,
                device.to_string(),
                prompt.point.clone(),
                Some(std::mem::take(&mut prompt.password)),
            );
            self.prompt = None;
        } else if cancel {
            self.prompt = None;
        }
    }

    /// What pressing Connect on a network does: connect to a saved or open one, ask for the
    /// password of a new one, or say that a network that needs a login is not supported yet.
    fn choose(&mut self, point: AccessPoint, device: &str) {
        let saved = self.state.get().known.get(&point.ssid).cloned();
        if let Some(saved) = saved {
            activate(&self.state, device.to_string(), saved, point.path);
        } else if point.enterprise {
            self.state.bg.toast(tr(
                "This network needs a login, which is not supported yet.",
            ));
        } else if point.secured {
            self.prompt = Some(Prompt {
                point,
                password: String::new(),
                fresh: true,
            });
        } else {
            add_and_activate(&self.state, device.to_string(), point, None);
        }
    }
}

impl Page for Wifi {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look_of = cx.look;
        if self.every.due(ui.ctx(), POLL_SECONDS) {
            let with_known = self.polls.is_multiple_of(KNOWN_EVERY);
            self.polls += 1;
            self.state
                .refresh(move |live| async move { look(&live, with_known).await });
        }
        let (reading, known) = {
            let state = self.state.get();
            (state.reading.clone(), state.known.clone())
        };
        let reading = match reading {
            None => {
                kit::group(ui, look_of, "", "", |rows| {
                    rows.row("wifi", tr("Looking for Wi-Fi…"), "", |ui| {
                        kit::spinner(ui, look_of);
                    });
                });
                return;
            }
            Some(Err(message)) => {
                kit::group(ui, look_of, "", "", |rows| {
                    rows.row("warning", &message, "", |_| {});
                });
                return;
            }
            Some(Ok(reading)) => reading,
        };
        let has_device = reading.device.is_some();
        let off = has_device && !reading.enabled;
        let status = match (has_device, reading.enabled, &reading.active) {
            (false, _, _) => tr("This computer has no Wi-Fi adapter."),
            (true, false, _) => tr("Wi-Fi is off."),
            (true, true, None) => tr("Not connected"),
            (true, true, Some(_)) => tr("Connected"),
        };
        let detail = if off {
            tr("Turn it on to see and join the networks around.")
        } else {
            reading.active.as_deref().unwrap_or("")
        };
        kit::group(ui, look_of, "", "", |rows| {
            if let Some(on) = kit::switch_row(
                rows,
                "wifi",
                tr("Wi-Fi"),
                "",
                reading.enabled && has_device,
                has_device,
            ) {
                set_radio(&self.state, on);
            }
            let icon = if reading.active.is_some() {
                "check"
            } else {
                "offline"
            };
            rows.row(icon, status, detail, |ui| {
                if off && kit::primary(ui, look_of, tr("Turn on")).clicked() {
                    set_radio(&self.state, true);
                }
            });
        });
        let Some(device) = reading.device.filter(|_| reading.enabled) else {
            self.prompt = None;
            return;
        };
        self.prompt(ui, look_of, &device);
        let points = network::visible(reading.points);
        let mut chosen = None;
        kit::group(ui, look_of, tr("Networks"), "", |rows| {
            for point in &points {
                let is_active = reading.active.as_deref() == Some(point.ssid.as_str());
                let note = if is_active {
                    tr("Connected")
                } else if known.contains_key(&point.ssid) {
                    tr("Saved")
                } else {
                    ""
                };
                rows.row("wifi", &point.ssid, note, |ui| {
                    if is_active {
                        if kit::button(ui, look_of, tr("Disconnect")).clicked() {
                            disconnect(&self.state, device.clone());
                        }
                    } else {
                        let name = format!("{}: {}", tr("Connect"), point.ssid);
                        let pressed = kit::button(ui, look_of, tr("Connect"));
                        ui.ctx()
                            .accesskit_node_builder(pressed.id, |node| node.set_label(name));
                        if pressed.clicked() {
                            chosen = Some(point.clone());
                        }
                    }
                    if point.secured {
                        let (rect, lock) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                        nodalix_nui::widgets::icon(ui, rect, "lock", look_of.quiet());
                        lock.on_hover_text(tr("Secured"));
                    }
                    signal(ui, look_of, point.strength);
                });
            }
        });
        if let Some(point) = chosen {
            self.choose(point, &device);
        }
    }
}
