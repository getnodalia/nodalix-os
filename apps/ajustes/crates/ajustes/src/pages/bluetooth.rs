//! Bluetooth, through BlueZ's D-Bus API: switch the adapter, see the devices around and the
//! ones already paired, connect, disconnect, pair and forget. A pairing that asks for a code is
//! answered by the desktop's own agent.

use std::collections::{HashMap, HashSet};

use ajustes_core::bluetooth::{self, Device};
use glib::variant::ToVariant;
use nodalix_nui::ui::Ui;

use crate::app::{Cx, Page};
use crate::bg::{Bg, Every, Live};
use crate::bus;
use crate::i18n::tr;
use crate::kit;

const BLUEZ: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const BATTERY: &str = "org.bluez.Battery1";
const POLL_SECONDS: f64 = 4.0;

type Interfaces = HashMap<String, HashMap<String, glib::Variant>>;

#[derive(Clone)]
struct Reading {
    /// The adapter's object path; none on a machine without Bluetooth.
    adapter: Option<String>,
    powered: bool,
    alias: String,
    devices: Vec<Device>,
}

#[derive(Default)]
struct State {
    /// `None` until the first look ends.
    reading: Option<Option<Reading>>,
    /// The page is on screen, so devices are looked for.
    looking: bool,
    scanning: bool,
    /// The devices being connected, disconnected or paired.
    busy: HashSet<String>,
}

async fn read(connection: &gio::DBusConnection) -> Option<Reading> {
    let reply = bus::call(
        connection,
        BLUEZ,
        "/",
        "org.freedesktop.DBus.ObjectManager",
        "GetManagedObjects",
        None,
    )
    .await
    .ok()?;
    let (objects,) = reply.get::<(HashMap<glib::variant::ObjectPath, Interfaces>,)>()?;
    let mut reading = Reading {
        adapter: None,
        powered: false,
        alias: String::new(),
        devices: Vec::new(),
    };
    let mut paths: Vec<_> = objects.keys().cloned().collect();
    paths.sort_by(|a, b| a.as_str().cmp(b.as_str()));
    for path in paths {
        let interfaces = &objects[&path];
        if let Some(adapter) = interfaces.get(ADAPTER) {
            // The first adapter is the one this page drives.
            if reading.adapter.is_none() {
                reading.adapter = Some(path.as_str().to_owned());
                reading.powered = adapter
                    .get("Powered")
                    .and_then(|v| v.get::<bool>())
                    .unwrap_or(false);
                reading.alias = adapter
                    .get("Alias")
                    .and_then(|v| v.get::<String>())
                    .unwrap_or_default();
            }
        }
        if let Some(device) = interfaces.get(DEVICE) {
            let text = |key: &str| {
                device
                    .get(key)
                    .and_then(|v| v.get::<String>())
                    .unwrap_or_default()
            };
            let flag = |key: &str| {
                device
                    .get(key)
                    .and_then(|v| v.get::<bool>())
                    .unwrap_or(false)
            };
            let name = text("Alias");
            let paired = flag("Paired");
            // A stranger known only by its address is no use to pick from.
            if !paired && !bluetooth::has_real_name(&name, &text("Address")) {
                continue;
            }
            reading.devices.push(Device {
                path: path.as_str().to_owned(),
                name,
                paired,
                connected: flag("Connected"),
                icon: text("Icon"),
                battery: interfaces
                    .get(BATTERY)
                    .and_then(|b| b.get("Percentage"))
                    .and_then(|v| v.get::<u8>()),
            });
        }
    }
    reading.devices = bluetooth::ordered(reading.devices);
    Some(reading)
}

/// Starts or stops the adapter looking for devices; asking for what is already so is fine.
async fn scan(live: &Live<State>, connection: &gio::DBusConnection) {
    let (wanted, adapter) = {
        let mut state = live.get();
        let reading = state.reading.as_ref().and_then(Option::as_ref);
        let adapter = reading.and_then(|r| r.adapter.clone());
        let wanted = state.looking && reading.is_some_and(|r| r.powered);
        if state.scanning == wanted || adapter.is_none() {
            return;
        }
        state.scanning = wanted;
        (wanted, adapter.unwrap_or_default())
    };
    let method = if wanted {
        "StartDiscovery"
    } else {
        "StopDiscovery"
    };
    // "Already in progress" and "not ready" are not worth a message.
    let _ = bus::call(connection, BLUEZ, &adapter, ADAPTER, method, None).await;
}

async fn look(live: &Live<State>) {
    let connection = bus::system().await;
    let reading = match &connection {
        Some(c) => read(c).await.filter(|r| r.adapter.is_some()),
        None => None,
    };
    live.set(|s| s.reading = Some(reading));
    // Devices only show up while the adapter is looking.
    if let Some(connection) = &connection {
        scan(live, connection).await;
    }
}

fn set_power(live: &Live<State>, adapter: String, on: bool) {
    live.run(move |live| async move {
        let Some(connection) = bus::system().await else {
            return;
        };
        let parameters = (ADAPTER, "Powered", on.to_variant()).to_variant();
        let result = bus::call(
            &connection,
            BLUEZ,
            &adapter,
            "org.freedesktop.DBus.Properties",
            "Set",
            Some(&parameters),
        )
        .await;
        if let Err(error) = result {
            live.bg.toast(error.message().to_string());
        }
        // An adapter that was off has stopped looking by itself.
        live.set(|s| s.scanning = false);
        look(&live).await;
    });
}

/// Connects or disconnects a paired device; pairs one that is not, and connects it.
fn act(live: &Live<State>, device: Device) {
    live.set(|s| {
        s.busy.insert(device.path.clone());
    });
    live.run(move |live| async move {
        if let Some(connection) = bus::system().await {
            let steps: &[&str] = if device.connected {
                &["Disconnect"]
            } else if device.paired {
                &["Connect"]
            } else {
                &["Pair", "Connect"]
            };
            for method in steps {
                if let Err(error) =
                    bus::call_slow(&connection, BLUEZ, &device.path, DEVICE, method, None).await
                {
                    live.bg
                        .toast(format!("{}: {}", device.name, error.message()));
                    break;
                }
            }
        }
        look(&live).await;
        live.set(|s| {
            s.busy.remove(&device.path);
        });
    });
}

fn forget(live: &Live<State>, adapter: String, path: String) {
    live.run(move |live| async move {
        let (Some(connection), Some(device)) = (bus::system().await, bus::object_path(&path))
        else {
            return;
        };
        let parameters = glib::Variant::tuple_from_iter([device.to_variant()]);
        if let Err(error) = bus::call(
            &connection,
            BLUEZ,
            &adapter,
            ADAPTER,
            "RemoveDevice",
            Some(&parameters),
        )
        .await
        {
            live.bg.toast(error.message().to_string());
        }
        look(&live).await;
    });
}

/// The picture for the kind of device BlueZ suggests.
fn kind_icon(icon: &str) -> &'static str {
    match icon {
        "audio-headset" | "audio-headphones" => "headphones",
        "audio-card" => "volume",
        "input-keyboard" => "text-box",
        "input-mouse" | "input-tablet" => "select",
        "input-gaming" => "play",
        "computer" => "monitor",
        "camera-photo" | "camera-video" => "camera",
        "printer" => "print",
        _ => "link",
    }
}

pub struct Bluetooth {
    state: Live<State>,
    every: Every,
}

impl Bluetooth {
    pub fn new(bg: &Bg) -> Self {
        Self {
            state: Live::new(bg, State::default()),
            every: Every::default(),
        }
    }
}

impl Page for Bluetooth {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look_of = cx.look;
        let returned = !std::mem::replace(&mut self.state.get().looking, true);
        if returned {
            self.every.now();
        }
        if self.every.due(ui.ctx(), POLL_SECONDS) {
            self.state.refresh(|live| async move { look(&live).await });
        }
        let (reading, busy) = {
            let state = self.state.get();
            (state.reading.clone(), state.busy.clone())
        };
        let reading = match reading {
            None => {
                kit::group(ui, look_of, "", "", |rows| {
                    rows.row("link", tr("Looking for Bluetooth…"), "", |ui| {
                        kit::spinner(ui, look_of);
                    });
                });
                return;
            }
            Some(None) => {
                kit::group(ui, look_of, "", "", |rows| {
                    rows.row(
                        "warning",
                        tr("This computer has no Bluetooth adapter."),
                        "",
                        |_| {},
                    );
                });
                return;
            }
            Some(Some(reading)) => reading,
        };
        let Some(adapter) = reading.adapter.clone() else {
            return;
        };
        kit::group(ui, look_of, "", "", |rows| {
            if let Some(on) =
                kit::switch_row(rows, "link", tr("Bluetooth"), "", reading.powered, true)
            {
                set_power(&self.state, adapter.clone(), on);
            }
            if reading.powered {
                rows.row("monitor", tr("Visible as"), &reading.alias, |ui| {
                    kit::spinner(ui, look_of);
                });
            } else {
                rows.row("monitor", tr("Bluetooth is off."), "", |_| {});
            }
        });
        if !reading.powered || reading.devices.is_empty() {
            return;
        }
        let mut forgotten = None;
        kit::group(ui, look_of, tr("Devices"), "", |rows| {
            for device in &reading.devices {
                let state = if device.connected {
                    tr("Connected")
                } else if device.paired {
                    tr("Paired")
                } else {
                    ""
                };
                let detail = match device.battery {
                    Some(percent) if device.connected => format!("{state} · {percent} %"),
                    _ => state.to_string(),
                };
                rows.row(kind_icon(&device.icon), &device.name, &detail, |ui| {
                    let free = !busy.contains(&device.path);
                    let words = if device.connected {
                        tr("Disconnect")
                    } else if device.paired {
                        tr("Connect")
                    } else {
                        tr("Pair")
                    };
                    ui.add_enabled_ui(free, |ui| {
                        let pressed = kit::button(ui, look_of, words);
                        let name = format!("{words}: {}", device.name);
                        ui.ctx()
                            .accesskit_node_builder(pressed.id, |node| node.set_label(name));
                        if pressed.clicked() {
                            act(&self.state, device.clone());
                        }
                        if device.paired {
                            let pressed = kit::button(ui, look_of, tr("Forget"));
                            let name = format!("{}: {}", tr("Forget"), device.name);
                            ui.ctx()
                                .accesskit_node_builder(pressed.id, |node| node.set_label(name));
                            if pressed.clicked() {
                                forgotten = Some(device.path.clone());
                            }
                        }
                    });
                    if !free {
                        kit::spinner(ui, look_of);
                    }
                    if device.connected && device.battery.is_some() {
                        let (rect, _) = ui.allocate_exact_size(
                            nodalix_nui::ui::vec2(16.0, 16.0),
                            nodalix_nui::ui::Sense::hover(),
                        );
                        nodalix_nui::widgets::icon(ui, rect, "battery", look_of.quiet());
                    }
                });
            }
        });
        if let Some(path) = forgotten {
            forget(&self.state, adapter, path);
        }
    }

    fn leave(&mut self) {
        self.state.get().looking = false;
        self.state.run(|live| async move {
            if let Some(connection) = bus::system().await {
                scan(&live, &connection).await;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_text_is_translated() {
        for text in [
            "Looking for Bluetooth…",
            "This computer has no Bluetooth adapter.",
            "Visible as",
            "Bluetooth is off.",
            "Paired",
            "Pair",
            "Forget",
        ] {
            assert!(crate::i18n::has_translation(text), "{text}");
        }
    }
}
