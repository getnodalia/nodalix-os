//! IPv4 addresses and name servers of the saved wired and Wi-Fi connections, read from
//! NetworkManager and written with `nmcli`, which knows every setting it must keep in step. It is
//! part of the Network page.

use std::collections::HashMap;

use ajustes_core::addresses::{self, Form, Method, Problem};
use nodalix_nui::theme::Look;
use nodalix_nui::ui::Ui;

use crate::bg::{Bg, Live};
use crate::bus;
use crate::cmd::capture;
use crate::i18n::tr;
use crate::kit::{self, Rows};
use crate::nm::{CONNECTION, NM, SETTINGS, SETTINGS_PATH};

/// A saved connection the form can edit.
#[derive(Clone)]
struct Profile {
    path: String,
    uuid: String,
    name: String,
}

#[derive(Default)]
struct State {
    profiles: Vec<Profile>,
    /// What NetworkManager has for the chosen connection, and a number that changes with it.
    loaded: Option<(u64, Form)>,
    applying: bool,
}

fn problem_text(problem: Problem) -> &'static str {
    match problem {
        Problem::BadAddress => "That is not an IPv4 address",
        Problem::BadPrefix => {
            "The mask must be a length such as 24 or a mask such as 255.255.255.0"
        }
        Problem::BadGateway => "The gateway is not an IPv4 address",
        Problem::BadDns => "The name servers must be addresses, separated by spaces or commas",
    }
}

type Settings = HashMap<String, HashMap<String, glib::Variant>>;

/// The form's values out of a connection's settings.
fn form_of(settings: &Settings) -> Form {
    let empty = HashMap::new();
    let ipv4 = settings.get("ipv4").unwrap_or(&empty);
    let method = ipv4
        .get("method")
        .and_then(|v| v.get::<String>())
        .map_or(Method::Auto, |m| Method::from_nm(&m));
    let first = ipv4
        .get("address-data")
        .and_then(|v| v.get::<Vec<HashMap<String, glib::Variant>>>())
        .and_then(|list| list.into_iter().next());
    let address = first
        .as_ref()
        .and_then(|a| a.get("address").and_then(|v| v.get::<String>()))
        .unwrap_or_default();
    let prefix = first
        .as_ref()
        .and_then(|a| a.get("prefix").and_then(|v| v.get::<u32>()))
        .map(|p| p.to_string())
        .unwrap_or_default();
    let gateway = ipv4
        .get("gateway")
        .and_then(|v| v.get::<String>())
        .unwrap_or_default();
    // `dns-data` holds the servers as text; older NetworkManagers only have `dns`, with each
    // address as a number in network byte order.
    let dns: Vec<String> = ipv4
        .get("dns-data")
        .and_then(|v| v.get::<Vec<String>>())
        .or_else(|| {
            ipv4.get("dns")
                .and_then(|v| v.get::<Vec<u32>>())
                .map(|list| {
                    list.into_iter()
                        .map(|n| std::net::Ipv4Addr::from(n.to_ne_bytes()).to_string())
                        .collect()
                })
        })
        .unwrap_or_default();
    let ignore = ipv4
        .get("ignore-auto-dns")
        .and_then(|v| v.get::<bool>())
        .unwrap_or(false);
    Form {
        method,
        address,
        prefix,
        gateway,
        auto_dns: !ignore,
        dns: dns.join(" "),
    }
}

async fn settings_of(connection: &gio::DBusConnection, path: &str) -> Option<Settings> {
    bus::call(connection, NM, path, CONNECTION, "GetSettings", None)
        .await
        .ok()?
        .get::<(Settings,)>()
        .map(|(s,)| s)
}

/// The saved wired and Wi-Fi connections.
async fn profiles() -> Vec<Profile> {
    let Some(system) = bus::system().await else {
        return Vec::new();
    };
    let Some(paths) = bus::call(
        &system,
        NM,
        SETTINGS_PATH,
        SETTINGS,
        "ListConnections",
        None,
    )
    .await
    .ok()
    .and_then(|r| r.get::<(Vec<glib::variant::ObjectPath>,)>())
    .map(|(p,)| p) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for path in paths {
        let Some(settings) = settings_of(&system, path.as_str()).await else {
            continue;
        };
        let Some(header) = settings.get("connection") else {
            continue;
        };
        let text = |key: &str| {
            header
                .get(key)
                .and_then(|v| v.get::<String>())
                .unwrap_or_default()
        };
        if !matches!(text("type").as_str(), "802-3-ethernet" | "802-11-wireless") {
            continue;
        }
        found.push(Profile {
            path: path.as_str().to_owned(),
            uuid: text("uuid"),
            name: text("id"),
        });
    }
    found.sort_by_key(|p| p.name.to_lowercase());
    found
}

/// Reads the values of one connection for the form.
fn load(live: &Live<State>, path: String, turn: u64) {
    live.run(move |live| async move {
        let Some(system) = bus::system().await else {
            return;
        };
        let Some(settings) = settings_of(&system, &path).await else {
            return;
        };
        let form = form_of(&settings);
        live.set(|s| s.loaded = Some((turn, form)));
    });
}

fn apply(live: &Live<State>, uuid: String, form: Form) {
    live.set(|s| s.applying = true);
    live.run(move |live| async move {
        let args = addresses::modify_args(&uuid, &form);
        let argv: Vec<&str> = args.iter().map(String::as_str).collect();
        let result = capture(&argv, None).await;
        if result.ok {
            // Applying it again is what makes a running connection take the change; a
            // connection that is not running stays off.
            let up = capture(&["nmcli", "connection", "up", "uuid", &uuid], None).await;
            live.bg.toast(tr(if up.ok {
                "Applied"
            } else {
                "Saved. It will apply the next time the connection starts"
            }));
        } else {
            live.bg.toast(result.err.trim().to_string());
        }
        live.set(|s| s.applying = false);
    });
}

fn empty_form() -> Form {
    Form {
        method: Method::Auto,
        address: String::new(),
        prefix: String::new(),
        gateway: String::new(),
        auto_dns: true,
        dns: String::new(),
    }
}

/// A row with a box for one of the form's texts.
fn field(rows: &mut Rows<'_>, title: &str, text: &mut String) {
    let look = rows.look();
    rows.row("", title, "", |ui| {
        kit::entry(ui, look, text, title, false);
    });
}

pub struct Addresses {
    state: Live<State>,
    /// The chosen connection, by its place in the list.
    chosen: usize,
    /// What the person is editing.
    form: Form,
    /// The connection whose values were asked for last, and the number of that request.
    wanted: Option<(String, u64)>,
    /// The number of the values the form was filled with.
    filled: u64,
}

impl Addresses {
    pub fn new(bg: &Bg) -> Self {
        let state = Live::new(bg, State::default());
        state.run(|live| async move {
            let found = profiles().await;
            live.set(|s| s.profiles = found);
        });
        Self {
            state,
            chosen: 0,
            form: empty_form(),
            wanted: None,
            filled: 0,
        }
    }

    pub fn show(&mut self, ui: &mut Ui, look: &Look) {
        let (profiles, loaded, applying) = {
            let state = self.state.get();
            (state.profiles.clone(), state.loaded.clone(), state.applying)
        };
        let Some(profile) = profiles.get(self.chosen).or_else(|| profiles.first()) else {
            return;
        };
        if self
            .wanted
            .as_ref()
            .is_none_or(|(path, _)| *path != profile.path)
        {
            let turn = self.wanted.as_ref().map_or(1, |(_, turn)| turn + 1);
            self.wanted = Some((profile.path.clone(), turn));
            load(&self.state, profile.path.clone(), turn);
        }
        if let Some((turn, form)) = loaded {
            let current = self
                .wanted
                .as_ref()
                .is_some_and(|(_, wanted)| *wanted == turn);
            if current && self.filled != turn {
                self.form = form;
                self.filled = turn;
            }
        }

        let names: Vec<&str> = profiles.iter().map(|p| p.name.as_str()).collect();
        let methods: Vec<&str> = Method::ALL.iter().map(|m| tr(m.title())).collect();
        let (chosen, form) = (&mut self.chosen, &mut self.form);
        let mut send = false;
        kit::group(
            ui,
            look,
            tr("Addresses and DNS"),
            tr("The IP address and name servers of a saved connection"),
            |rows| {
                rows.row("globe", tr("Connection"), "", |ui| {
                    if let Some(at) = kit::pick(
                        ui,
                        look,
                        "address-connection",
                        tr("Connection"),
                        &names,
                        Some((*chosen).min(names.len() - 1)),
                        260.0,
                    ) {
                        *chosen = at;
                    }
                });
                let method = Method::ALL.iter().position(|m| *m == form.method);
                rows.row("", tr("IPv4"), "", |ui| {
                    let picked = kit::pick(
                        ui,
                        look,
                        "address-method",
                        tr("IPv4"),
                        &methods,
                        method,
                        220.0,
                    );
                    if let Some(method) = picked.and_then(|at| Method::ALL.get(at)) {
                        form.method = *method;
                    }
                });
                // Only the rows the chosen method uses.
                if form.method == Method::Manual {
                    field(rows, tr("Address"), &mut form.address);
                    field(rows, tr("Mask or prefix length"), &mut form.prefix);
                    field(rows, tr("Gateway"), &mut form.gateway);
                }
                if form.method == Method::Auto {
                    let auto = form.auto_dns;
                    if let Some(on) = kit::switch_row(
                        rows,
                        "",
                        tr("Also use the name servers of the network"),
                        "",
                        auto,
                        true,
                    ) {
                        form.auto_dns = on;
                    }
                }
                if matches!(form.method, Method::Auto | Method::Manual) {
                    field(rows, tr("Name servers"), &mut form.dns);
                }
                rows.row(
                    "",
                    tr("The connection restarts to apply the change"),
                    "",
                    |ui| {
                        ui.add_enabled_ui(!applying, |ui| {
                            send = kit::primary(ui, look, tr("Apply")).clicked();
                        });
                    },
                );
            },
        );
        if send {
            // The values on show must be those of this connection.
            let ready = self
                .wanted
                .as_ref()
                .is_some_and(|(_, turn)| *turn == self.filled);
            if let Err(problem) = addresses::check(&self.form) {
                self.state.bg.toast(tr(problem_text(problem)));
            } else if ready {
                apply(&self.state, profile.uuid.clone(), self.form.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glib::variant::ToVariant;

    #[test]
    fn every_text_is_translated() {
        for text in [
            "Addresses and DNS",
            "The IP address and name servers of a saved connection",
            "Connection",
            "IPv4",
            "Address",
            "Mask or prefix length",
            "Gateway",
            "Also use the name servers of the network",
            "Name servers",
            "The connection restarts to apply the change",
            "Saved. It will apply the next time the connection starts",
            "Applied",
            "Automatic (DHCP)",
            "Manual",
            "Link-local only",
            "Disabled",
        ] {
            assert!(crate::i18n::has_translation(text), "{text}");
        }
        for problem in [
            Problem::BadAddress,
            Problem::BadPrefix,
            Problem::BadGateway,
            Problem::BadDns,
        ] {
            assert!(crate::i18n::has_translation(problem_text(problem)));
        }
    }

    #[test]
    fn the_form_comes_from_the_settings() {
        let mut ipv4: HashMap<String, glib::Variant> = HashMap::new();
        ipv4.insert("method".into(), "manual".to_variant());
        ipv4.insert("gateway".into(), "10.0.0.1".to_variant());
        ipv4.insert("ignore-auto-dns".into(), true.to_variant());
        ipv4.insert(
            "dns-data".into(),
            vec!["1.1.1.1".to_owned(), "9.9.9.9".to_owned()].to_variant(),
        );
        let mut address: HashMap<String, glib::Variant> = HashMap::new();
        address.insert("address".into(), "10.0.0.5".to_variant());
        address.insert("prefix".into(), 24u32.to_variant());
        ipv4.insert("address-data".into(), vec![address].to_variant());
        let mut settings = Settings::new();
        settings.insert("ipv4".into(), ipv4);
        let form = form_of(&settings);
        assert_eq!(form.method, Method::Manual);
        assert_eq!(form.address, "10.0.0.5");
        assert_eq!(form.prefix, "24");
        assert_eq!(form.gateway, "10.0.0.1");
        assert!(!form.auto_dns);
        assert_eq!(form.dns, "1.1.1.1 9.9.9.9");
        // No ipv4 section is an automatic connection.
        assert_eq!(form_of(&Settings::new()).method, Method::Auto);
    }
}
