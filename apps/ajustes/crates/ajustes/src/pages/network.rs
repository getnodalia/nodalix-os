//! Network: whether there is internet, and the wired adapters with their address and a switch to
//! connect or disconnect each, the VPN connections, the proxy, and the address and name servers of
//! a saved connection.

use ajustes_core::network::{self as core, DeviceState};
use glib::variant::ToVariant;
use nodalix_nui::ui::Ui;
use nodalix_nui::Reply;

use super::addresses::Addresses;
use super::proxy::Proxy;
use super::vpn::VpnList;
use crate::app::{Cx, Page};
use crate::bg::{Bg, Every, Live};
use crate::bus;
use crate::i18n::tr;
use crate::kit;
use crate::nm::{DEVICE, IP4_CONFIG, NM, NM_PATH};

const POLL_SECONDS: f64 = 5.0;

#[derive(Clone, PartialEq, Eq)]
struct Adapter {
    path: String,
    name: String,
    state: DeviceState,
    address: Option<String>,
}

#[derive(Clone)]
struct Reading {
    /// `NMConnectivityState`: 4 is full internet, 3 limited, 2 behind a portal, 1 none.
    connectivity: u32,
    adapters: Vec<Adapter>,
}

#[derive(Clone, Default)]
enum State {
    #[default]
    Looking,
    Missing,
    Read(Reading),
}

/// The first IPv4 address in `AddressData`, a list of dictionaries with an `address` text.
fn first_address(data: &glib::Variant) -> Option<String> {
    let list = data.get::<Vec<std::collections::HashMap<String, glib::Variant>>>()?;
    list.first()?.get("address")?.get::<String>()
}

async fn read(connection: &gio::DBusConnection) -> Option<Reading> {
    let manager = bus::properties(connection, NM, NM_PATH, NM).await?;
    let connectivity = manager
        .get("Connectivity")
        .and_then(|v| v.get::<u32>())
        .unwrap_or(0);
    let paths = bus::call(connection, NM, NM_PATH, NM, "GetDevices", None)
        .await
        .ok()
        .and_then(|r| r.get::<(Vec<glib::variant::ObjectPath>,)>())
        .map(|(p,)| p)
        .unwrap_or_default();
    let mut adapters = Vec::new();
    for path in paths {
        let Some(props) = bus::properties(connection, NM, path.as_str(), DEVICE).await else {
            continue;
        };
        if props.get("DeviceType").and_then(|v| v.get::<u32>()) != Some(core::DEVICE_TYPE_ETHERNET)
        {
            continue;
        }
        let state =
            core::device_state(props.get("State").and_then(|v| v.get::<u32>()).unwrap_or(0));
        let mut address = None;
        if let Some(config) = props
            .get("Ip4Config")
            .and_then(|v| v.get::<glib::variant::ObjectPath>())
            .filter(|p| p.as_str() != "/")
        {
            address = bus::properties(connection, NM, config.as_str(), IP4_CONFIG)
                .await
                .and_then(|c| c.get("AddressData").and_then(first_address));
        }
        adapters.push(Adapter {
            path: path.as_str().to_owned(),
            name: props
                .get("Interface")
                .and_then(|v| v.get::<String>())
                .unwrap_or_default(),
            state,
            address,
        });
    }
    Some(Reading {
        connectivity,
        adapters,
    })
}

async fn look(live: &Live<State>) {
    let reading = match bus::system().await {
        Some(connection) => read(&connection).await,
        None => None,
    };
    let state = reading.map_or(State::Missing, State::Read);
    live.set(|s| *s = state);
}

/// Disconnects the adapter, or connects it with whichever saved connection suits it
/// (NetworkManager picks one when it is given "/").
fn switch(live: &Live<State>, device: String, connected: bool) {
    live.run(move |live| async move {
        let Some(connection) = bus::system().await else {
            return;
        };
        let result = if connected {
            bus::call(&connection, NM, &device, DEVICE, "Disconnect", None).await
        } else {
            let (Some(device), Some(root)) = (bus::object_path(&device), bus::object_path("/"))
            else {
                return;
            };
            let parameters = glib::Variant::tuple_from_iter([
                root.to_variant(),
                device.to_variant(),
                root.to_variant(),
            ]);
            bus::call(
                &connection,
                NM,
                NM_PATH,
                NM,
                "ActivateConnection",
                Some(&parameters),
            )
            .await
        };
        if let Err(error) = result {
            live.bg.toast(error.message().to_string());
        }
        // The adapter takes a moment to get there.
        for seconds in [1, 3] {
            glib::timeout_future_seconds(seconds).await;
            look(&live).await;
        }
    });
}

fn connectivity_icon(state: u32) -> &'static str {
    match state {
        4 => "globe",
        3 | 2 => "warning",
        _ => "offline",
    }
}

fn connectivity_text(state: u32) -> &'static str {
    match state {
        4 => tr("Connected to the internet"),
        3 => tr("Limited connection"),
        2 => tr("Sign in to the network"),
        1 => tr("No internet"),
        _ => tr("Unknown"),
    }
}

fn state_text(state: DeviceState) -> &'static str {
    match state {
        DeviceState::Connected => tr("Connected"),
        DeviceState::Connecting => tr("Connecting…"),
        DeviceState::Disconnected => tr("Not connected"),
        DeviceState::Failed => tr("Could not connect"),
        DeviceState::Unavailable => tr("Cable unplugged"),
    }
}

pub struct Network {
    state: Live<State>,
    every: Every,
    vpn: VpnList,
    proxy: Proxy,
    addresses: Addresses,
}

impl Network {
    pub fn new(bg: &Bg) -> Self {
        Self {
            state: Live::new(bg, State::Looking),
            every: Every::default(),
            vpn: VpnList::new(bg),
            proxy: Proxy::new(),
            addresses: Addresses::new(bg),
        }
    }

    fn adapters(&self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look_of = cx.look;
        let state = self.state.get().clone();
        let (icon, text) = match &state {
            State::Looking => ("offline", tr("Looking for the network…")),
            State::Missing => ("offline", tr("NetworkManager is not available.")),
            State::Read(reading) => (
                connectivity_icon(reading.connectivity),
                connectivity_text(reading.connectivity),
            ),
        };
        kit::group(ui, look_of, "", "", |rows| {
            rows.row(icon, text, "", |_| {});
        });
        let State::Read(reading) = state else {
            return;
        };
        if reading.adapters.is_empty() {
            return;
        }
        kit::group(ui, look_of, tr("Wired"), "", |rows| {
            for adapter in &reading.adapters {
                let detail = match &adapter.address {
                    Some(address) if adapter.state == DeviceState::Connected => {
                        format!("{} · {address}", state_text(adapter.state))
                    }
                    _ => state_text(adapter.state).to_string(),
                };
                rows.row("globe", &adapter.name, &detail, |ui| {
                    if matches!(
                        adapter.state,
                        DeviceState::Connected | DeviceState::Disconnected | DeviceState::Failed
                    ) {
                        let connected = adapter.state == DeviceState::Connected;
                        let words = if connected {
                            tr("Disconnect")
                        } else {
                            tr("Connect")
                        };
                        if kit::button(ui, look_of, words).clicked() {
                            switch(&self.state, adapter.path.clone(), connected);
                        }
                    }
                });
            }
        });
    }
}

impl Page for Network {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        if self.every.due(ui.ctx(), POLL_SECONDS) {
            self.state.refresh(|live| async move { look(&live).await });
            self.vpn.refresh();
        }
        self.adapters(ui, cx);
        self.vpn.show(ui, cx);
        self.proxy.show(ui, cx.look);
        self.addresses.show(ui, cx.look);
    }

    fn reply(&mut self, reply: Reply, _cx: &mut Cx<'_>) {
        self.vpn.reply(reply);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_text_is_translated() {
        for text in [
            "Connected to the internet",
            "Limited connection",
            "Sign in to the network",
            "No internet",
            "Connecting…",
            "Could not connect",
            "Cable unplugged",
            "Wired",
            "Addresses and DNS",
            "Looking for the network…",
        ] {
            assert!(crate::i18n::has_translation(text), "{text}");
        }
    }
}
