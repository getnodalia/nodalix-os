//! Sharing: the name of this device, as the network sees it. File sharing between devices is
//! the LocalSend page.

use gio::prelude::*;
use glib::variant::ToVariant;
use nodalix_nui::ui::Ui;

use crate::app::{Cx, Page};
use crate::bg::{Bg, Live};
use crate::bus;
use crate::i18n::tr;
use crate::kit;

const HOSTNAME: &str = "org.freedesktop.hostname1";
const HOSTNAME_PATH: &str = "/org/freedesktop/hostname1";

/// The network name that goes with a device name typed as text: lowercase letters, digits and
/// hyphens, no longer than a host name may be.
pub fn static_hostname(pretty: &str) -> String {
    let mut name = String::new();
    for c in pretty.trim().chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() {
            name.push(c);
        } else if !name.is_empty() && !name.ends_with('-') {
            name.push('-');
        }
    }
    let name = name.trim_end_matches('-');
    name.chars()
        .take(63)
        .collect::<String>()
        .trim_end_matches('-')
        .to_owned()
}

#[derive(Clone, Default)]
struct State {
    /// The name service did not answer.
    missing: bool,
    /// The name people see; empty until it is read.
    name: String,
    /// The name the network sees.
    host: String,
}

/// Read now from the service: a proxy's cache is emptied whenever `hostnamed` exits for being
/// idle, which left the name blank.
async fn read(live: &Live<State>, proxy: &gio::DBusProxy) {
    let all = bus::properties(&proxy.connection(), HOSTNAME, HOSTNAME_PATH, HOSTNAME)
        .await
        .unwrap_or_default();
    let text = |key: &str| {
        all.get(key)
            .and_then(|v| v.str().map(str::to_owned))
            .unwrap_or_default()
    };
    let pretty = text("PrettyHostname");
    let host = text("Hostname");
    let shown = if pretty.is_empty() {
        host.clone()
    } else {
        pretty
    };
    if shown.is_empty() {
        return;
    }
    live.set(|s| {
        s.name = shown;
        s.host = host;
    });
}

async fn service() -> Option<gio::DBusProxy> {
    bus::proxy(gio::BusType::System, HOSTNAME, HOSTNAME_PATH, HOSTNAME).await
}

fn watch(live: &Live<State>) {
    live.run(|live| async move {
        let Some(proxy) = service().await else {
            live.set(|s| s.missing = true);
            return;
        };
        read(&live, &proxy).await;
        bus::on_change(&proxy, {
            let (live, proxy) = (live.clone(), proxy.clone());
            move || {
                if proxy.name_owner().is_some() {
                    let (live, proxy) = (live.clone(), proxy.clone());
                    glib::spawn_future_local(async move { read(&live, &proxy).await });
                }
            }
        });
        // The proxy lives as long as this task.
        std::future::pending::<()>().await;
    });
}

fn rename(live: &Live<State>, pretty: String, host: String) {
    live.run(move |live| async move {
        let Some(proxy) = service().await else {
            return;
        };
        let calls = [
            ("SetPrettyHostname", (pretty, true).to_variant()),
            ("SetStaticHostname", (host, true).to_variant()),
        ];
        for (method, args) in calls {
            if let Err(error) = proxy
                .call_future(method, Some(&args), gio::DBusCallFlags::NONE, -1)
                .await
            {
                live.bg.toast(error.message().to_string());
                break;
            }
        }
        read(&live, &proxy).await;
    });
}

pub struct Sharing {
    state: Live<State>,
    /// What is in the field.
    typed: String,
    /// The stored name the field was last filled with.
    saved: String,
}

impl Sharing {
    pub fn new(bg: &Bg) -> Self {
        let state = Live::new(bg, State::default());
        watch(&state);
        Self {
            state,
            typed: String::new(),
            saved: String::new(),
        }
    }
}

impl Page for Sharing {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look = cx.look;
        let state = self.state.get().clone();
        if state.name != self.saved {
            self.typed.clone_from(&state.name);
            self.saved.clone_from(&state.name);
        }
        let description = if state.missing {
            tr("The name service is not available.")
        } else {
            tr("The name other devices see on the network")
        };
        let known = !self.saved.is_empty();
        let changed = !static_hostname(&self.typed).is_empty() && self.typed != self.saved;
        let typed = &mut self.typed;
        let mut apply = false;
        kit::group(ui, look, tr("This device"), description, |rows| {
            rows.row("monitor", tr("Device name"), "", |ui| {
                ui.add_enabled_ui(known && changed, |ui| {
                    apply = kit::button(ui, look, tr("Apply")).clicked();
                });
                ui.add_enabled_ui(known, |ui| {
                    let field = kit::entry(ui, look, typed, tr("Device name"), false);
                    apply |= changed
                        && field.lost_focus()
                        && ui.input(|i| i.key_pressed(nodalix_nui::ui::Key::Enter));
                });
            });
            rows.row("globe", tr("Network name"), &state.host, |_| {});
        });
        if apply {
            let pretty = self.typed.trim().to_string();
            let host = static_hostname(&pretty);
            if !host.is_empty() {
                rename(&self.state, pretty, host);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_network_name_is_made_of_letters_digits_and_hyphens() {
        assert_eq!(static_hostname("Portátil de Daniel"), "port-til-de-daniel");
        assert_eq!(static_hostname("  PC  "), "pc");
        assert_eq!(static_hostname("--a__b--"), "a-b");
        assert_eq!(static_hostname("***"), "");
    }

    #[test]
    fn the_network_name_is_at_most_63_characters() {
        assert_eq!(static_hostname(&"a".repeat(100)).len(), 63);
    }
}
