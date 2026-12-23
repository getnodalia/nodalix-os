//! VPN connections, through NetworkManager: the ones that are saved (WireGuard and the plug-in
//! kinds such as OpenVPN), to connect, disconnect and remove, and importing a configuration file.
//! It is part of the Network page.

use std::collections::HashMap;

use glib::variant::ToVariant;
use nodalix_nui::ui::Ui;
use nodalix_nui::Reply;

use crate::app::Cx;
use crate::bg::{Bg, Live};
use crate::bus;
use crate::cmd::capture;
use crate::i18n::tr;
use crate::kit;
use crate::nm::{CONNECTION, NM, NM_PATH, SETTINGS, SETTINGS_PATH};

const ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";

#[derive(Clone, PartialEq, Eq)]
struct Vpn {
    /// The saved connection's object path.
    path: String,
    name: String,
    /// The active connection's path while it is connected or connecting.
    active: Option<String>,
}

/// The saved VPN connections, each with its active connection if there is one.
async fn read(connection: &gio::DBusConnection) -> Option<Vec<Vpn>> {
    let paths = bus::call(
        connection,
        NM,
        SETTINGS_PATH,
        SETTINGS,
        "ListConnections",
        None,
    )
    .await
    .ok()?
    .get::<(Vec<glib::variant::ObjectPath>,)>()?
    .0;
    let mut active: HashMap<String, String> = HashMap::new();
    if let Some(all) = bus::properties(connection, NM, NM_PATH, NM).await {
        let actives = all
            .get("ActiveConnections")
            .and_then(|v| v.get::<Vec<glib::variant::ObjectPath>>())
            .unwrap_or_default();
        for path in actives {
            if let Some(props) = bus::properties(connection, NM, path.as_str(), ACTIVE).await {
                if let Some(saved) = props
                    .get("Connection")
                    .and_then(|v| v.get::<glib::variant::ObjectPath>())
                {
                    active.insert(saved.as_str().to_owned(), path.as_str().to_owned());
                }
            }
        }
    }
    let mut out = Vec::new();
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
        let Some(header) = settings.get("connection") else {
            continue;
        };
        let kind = header
            .get("type")
            .and_then(|v| v.get::<String>())
            .unwrap_or_default();
        if kind != "vpn" && kind != "wireguard" {
            continue;
        }
        out.push(Vpn {
            path: path.as_str().to_owned(),
            name: header
                .get("id")
                .and_then(|v| v.get::<String>())
                .unwrap_or_default(),
            active: active.get(path.as_str()).cloned(),
        });
    }
    out.sort_by_key(|vpn| vpn.name.to_lowercase());
    Some(out)
}

/// The `nmcli` connection type for a configuration file, by its extension.
fn import_type(file: &str) -> Option<&'static str> {
    match file.rsplit('.').next()?.to_lowercase().as_str() {
        "conf" => Some("wireguard"),
        "ovpn" => Some("openvpn"),
        _ => None,
    }
}

#[derive(Clone, Default)]
struct State {
    /// `None` until NetworkManager answered; without it there is nothing to list, and the
    /// import would go nowhere.
    list: Option<Vec<Vpn>>,
    /// The connection being switched or removed.
    busy: Option<String>,
}

async fn look(live: &Live<State>) {
    let found = match bus::system().await {
        Some(connection) => read(&connection).await,
        None => None,
    };
    live.set(|s| s.list = found);
}

fn switch(live: &Live<State>, vpn: Vpn) {
    live.set(|s| s.busy = Some(vpn.path.clone()));
    live.run(move |live| async move {
        if let Some(connection) = bus::system().await {
            let result = match &vpn.active {
                Some(active) => match bus::object_path(active) {
                    Some(active) => Some(
                        bus::call(
                            &connection,
                            NM,
                            NM_PATH,
                            NM,
                            "DeactivateConnection",
                            Some(&(active,).to_variant()),
                        )
                        .await,
                    ),
                    None => None,
                },
                None => match (bus::object_path(&vpn.path), bus::object_path("/")) {
                    (Some(saved), Some(root)) => {
                        let parameters = glib::Variant::tuple_from_iter([
                            saved.to_variant(),
                            root.to_variant(),
                            root.to_variant(),
                        ]);
                        Some(
                            bus::call_slow(
                                &connection,
                                NM,
                                NM_PATH,
                                NM,
                                "ActivateConnection",
                                Some(&parameters),
                            )
                            .await,
                        )
                    }
                    _ => None,
                },
            };
            if let Some(Err(error)) = result {
                live.bg.toast(error.message().to_string());
            }
        }
        look(&live).await;
        live.set(|s| s.busy = None);
    });
}

fn remove(live: &Live<State>, path: String) {
    live.run(move |live| async move {
        if let Some(connection) = bus::system().await {
            if let Err(error) = bus::call(&connection, NM, &path, CONNECTION, "Delete", None).await
            {
                live.bg.toast(error.message().to_string());
            }
        }
        look(&live).await;
    });
}

fn import(live: &Live<State>, path: std::path::PathBuf) {
    let path = path.to_string_lossy().into_owned();
    let Some(kind) = import_type(&path) else {
        live.bg
            .toast(tr("Choose a .conf (WireGuard) or .ovpn (OpenVPN) file"));
        return;
    };
    live.run(move |live| async move {
        let output = capture(
            &["nmcli", "connection", "import", "type", kind, "file", &path],
            None,
        )
        .await;
        live.bg.toast(tr(if output.ok {
            "VPN added"
        } else {
            "The configuration could not be imported"
        }));
        look(&live).await;
    });
}

pub struct VpnList {
    state: Live<State>,
    /// The chooser that is open is for a configuration to import.
    asked: bool,
}

impl VpnList {
    pub fn new(bg: &Bg) -> Self {
        Self {
            state: Live::new(bg, State::default()),
            asked: false,
        }
    }

    pub fn refresh(&self) {
        self.state.refresh(|live| async move { look(&live).await });
    }

    pub fn reply(&mut self, reply: Reply) {
        if !std::mem::take(&mut self.asked) {
            return;
        }
        match reply {
            Reply::Files(files) => {
                if let Some(path) = files.into_iter().next() {
                    import(&self.state, path);
                }
            }
            Reply::Failed(_, why) => self.state.bg.toast(why),
            _ => {}
        }
    }

    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look = cx.look;
        let state = self.state.get().clone();
        let Some(list) = state.list else {
            return;
        };
        let mut choose = false;
        let mut forget = None;
        kit::group(ui, look, tr("VPN"), "", |rows| {
            rows.row(
                "import",
                tr("Import a VPN configuration"),
                tr("A WireGuard (.conf) or OpenVPN (.ovpn) file"),
                |ui| choose = kit::button(ui, look, tr("Choose a file")).clicked(),
            );
            for vpn in &list {
                let on = vpn.active.is_some();
                let status = tr(if on { "Connected" } else { "Not connected" });
                let free = state.busy.is_none();
                rows.row("shield", &vpn.name, status, |ui| {
                    let bin = format!("{}: {}", tr("Remove"), vpn.name);
                    if kit::icon_button(ui, look, "delete", &bin).clicked() {
                        forget = Some(vpn.clone());
                    }
                    ui.add_enabled_ui(free, |ui| {
                        let words = tr(if on { "Disconnect" } else { "Connect" });
                        if kit::button(ui, look, words).clicked() {
                            switch(&self.state, vpn.clone());
                        }
                    });
                });
            }
        });
        if choose {
            self.asked = true;
            cx.choose_any(tr("Import a VPN configuration"));
        }
        if let Some(vpn) = forget {
            let live = self.state.clone();
            cx.confirm(tr("Remove this VPN?"), vpn.name, tr("Remove"), move || {
                remove(&live, vpn.path);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_imported_as_what_its_extension_says() {
        assert_eq!(import_type("/home/u/wg0.conf"), Some("wireguard"));
        assert_eq!(import_type("work.OVPN"), Some("openvpn"));
        assert_eq!(import_type("notes.txt"), None);
        assert_eq!(import_type("noextension"), None);
    }

    #[test]
    fn every_text_is_translated() {
        for text in [
            "VPN",
            "Import a VPN configuration",
            "A WireGuard (.conf) or OpenVPN (.ovpn) file",
            "Choose a file",
            "Choose a .conf (WireGuard) or .ovpn (OpenVPN) file",
            "VPN added",
            "The configuration could not be imported",
            "Remove this VPN?",
        ] {
            assert!(crate::i18n::has_translation(text), "{text}");
        }
    }
}
