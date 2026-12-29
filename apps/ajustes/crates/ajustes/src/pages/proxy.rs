//! The network proxy, from GNOME's `org.gnome.system.proxy`: none, a configuration address
//! (automatic) or a host and port for each kind of connection (manual). It is part of the Network
//! page.

use gio::prelude::*;
use nodalix_nui::theme::Look;
use nodalix_nui::ui::Ui;

use crate::gs::{self, s, Gs};
use crate::i18n::tr;
use crate::kit::{self, Rows};

const MODES: [(&str, gs::Val); 3] = [
    s("No proxy", "none"),
    s("Automatic", "auto"),
    s("Manual", "manual"),
];

/// The kinds of connection a manual proxy can be set for: the schema, and the titles of its host
/// and port.
const KINDS: [(&str, &str, &str); 3] = [
    ("org.gnome.system.proxy.http", "HTTP host", "HTTP port"),
    ("org.gnome.system.proxy.https", "HTTPS host", "HTTPS port"),
    ("org.gnome.system.proxy.socks", "SOCKS host", "SOCKS port"),
];

/// A text box for a string key, written as it is typed.
fn text_row(rows: &mut Rows<'_>, settings: &Gs, key: &str, title: &str, icon: &str) {
    if !settings.has(key) {
        return;
    }
    let look = rows.look();
    let store = settings.settings();
    let mut text = store.string(key).to_string();
    rows.row(icon, title, "", |ui| {
        ui.add_enabled_ui(store.is_writable(key), |ui| {
            if kit::entry(ui, look, &mut text, title, false).changed() {
                let _ = store.set_string(key, &text);
            }
        });
    });
}

pub struct Proxy {
    proxy: Option<Gs>,
    kinds: Vec<(Gs, &'static str, &'static str)>,
}

impl Proxy {
    pub fn new() -> Self {
        Self {
            proxy: gs::open("org.gnome.system.proxy"),
            kinds: KINDS
                .iter()
                .filter_map(|(schema, host, port)| Some((gs::open(schema)?, *host, *port)))
                .collect(),
        }
    }

    /// The rows that only matter for a mode appear while that mode is chosen. Nothing is drawn
    /// on a system without proxy settings.
    pub fn show(&mut self, ui: &mut Ui, look: &Look) {
        let Some(proxy) = &self.proxy else {
            return;
        };
        let Some(mode) = proxy.choice("mode", tr("Proxy"), &MODES) else {
            return;
        };
        let current = proxy.settings().string("mode");
        kit::group(ui, look, tr("Network proxy"), "", |rows| {
            mode.icon("globe").draw(rows);
            if current == "auto" {
                text_row(
                    rows,
                    proxy,
                    "autoconfig-url",
                    tr("Configuration address"),
                    "link",
                );
            }
        });
        if current != "manual" || !self.kinds.iter().any(|(kind, ..)| kind.has("host")) {
            return;
        }
        kit::group(ui, look, tr("Manual proxy"), "", |rows| {
            for (kind, host, port) in &self.kinds {
                text_row(rows, kind, "host", tr(host), "link");
                if let Some(port) = kind.spin("port", tr(port), (0.0, 65535.0, 1.0)) {
                    port.draw(rows);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_text_is_translated() {
        for text in [
            "Network proxy",
            "Proxy",
            "No proxy",
            "Automatic",
            "Manual",
            "Configuration address",
            "Manual proxy",
            "HTTP host",
            "HTTP port",
            "HTTPS host",
            "HTTPS port",
            "SOCKS host",
            "SOCKS port",
        ] {
            assert!(crate::i18n::has_translation(text), "{text}");
        }
    }
}
