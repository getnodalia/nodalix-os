//! Power: power mode, battery, suspend and the power button.

use gio::prelude::*;
use glib::variant::ToVariant;
use nodalix_nui::ui::Ui;

use crate::app::{Cx, Page};
use crate::bg::{Bg, Live};
use crate::bus;
use crate::gs::{self, i, s, Gs};
use crate::i18n::tr;
use crate::kit;

const POWER: &str = "org.gnome.settings-daemon.plugins.power";
const BUTTON: [(&str, gs::Val); 4] = [
    s("Suspend", "suspend"),
    s("Hibernate", "hibernate"),
    s("Ask what to do", "interactive"),
    s("Do nothing", "nothing"),
];
const SUSPEND: [(&str, gs::Val); 2] = [s("Never", "nothing"), s("Suspend", "suspend")];
const TIMEOUT: [(&str, gs::Val); 7] = [
    i("5 minutes", 300),
    i("15 minutes", 900),
    i("20 minutes", 1200),
    i("30 minutes", 1800),
    i("45 minutes", 2700),
    i("1 hour", 3600),
    i("2 hours", 7200),
];
/// `(label, power-profiles-daemon name)`.
const PROFILES: [(&str, &str); 3] = [
    ("Power saver", "power-saver"),
    ("Balanced", "balanced"),
    ("Performance", "performance"),
];

const PROFILES_BUS: &str = "net.hadess.PowerProfiles";
const PROFILES_PATH: &str = "/net/hadess/PowerProfiles";
const UPOWER: &str = "org.freedesktop.UPower";
const DISPLAY_DEVICE: &str = "/org/freedesktop/UPower/devices/DisplayDevice";
const DEVICE_IFACE: &str = "org.freedesktop.UPower.Device";

#[derive(Clone, Default)]
struct State {
    /// The active power mode; `None` when power-profiles-daemon is not running.
    profile: Option<String>,
    /// The battery charge; `None` on a machine without a battery.
    battery: Option<f64>,
}

/// Follows power-profiles-daemon and UPower for as long as the window is open.
fn watch(live: &Live<State>) {
    live.run(|live| async move {
        let Some(proxy) = bus::proxy(
            gio::BusType::System,
            PROFILES_BUS,
            PROFILES_PATH,
            PROFILES_BUS,
        )
        .await
        else {
            return;
        };
        let sync = {
            let (live, proxy) = (live.clone(), proxy.clone());
            move || {
                let active = bus::string_property(&proxy, "ActiveProfile");
                live.set(|s| s.profile = active);
            }
        };
        sync();
        bus::on_change(&proxy, sync);
        // The proxy lives as long as this task.
        std::future::pending::<()>().await;
    });
    live.run(|live| async move {
        let Some(proxy) =
            bus::proxy(gio::BusType::System, UPOWER, DISPLAY_DEVICE, DEVICE_IFACE).await
        else {
            return;
        };
        let sync = {
            let (live, proxy) = (live.clone(), proxy.clone());
            move || {
                let present = bus::bool_property(&proxy, "IsPresent").unwrap_or(false);
                let percent = proxy
                    .cached_property("Percentage")
                    .and_then(|v| v.get::<f64>());
                live.set(|s| s.battery = percent.filter(|_| present));
            }
        };
        sync();
        bus::on_change(&proxy, sync);
        std::future::pending::<()>().await;
    });
}

fn set_profile(live: &Live<State>, name: &'static str) {
    live.run(move |live| async move {
        let Some(proxy) = bus::proxy(
            gio::BusType::System,
            PROFILES_BUS,
            PROFILES_PATH,
            PROFILES_BUS,
        )
        .await
        else {
            return;
        };
        // A refused change leaves the mode that is really active on show.
        if bus::set_property(&proxy, PROFILES_BUS, "ActiveProfile", &name.to_variant())
            .await
            .is_ok()
        {
            live.set(|s| s.profile = Some(name.to_string()));
        }
    });
}

pub struct Power {
    state: Live<State>,
    power: Option<Gs>,
    interface: Option<Gs>,
    session: Option<Gs>,
}

impl Power {
    pub fn new(bg: &Bg) -> Self {
        let state = Live::new(bg, State::default());
        watch(&state);
        Self {
            state,
            power: gs::open(POWER),
            interface: gs::open("org.gnome.desktop.interface"),
            session: gs::open("org.gnome.desktop.session"),
        }
    }
}

impl Page for Power {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look = cx.look;
        let state = self.state.get().clone();
        let mode = state
            .profile
            .as_deref()
            .and_then(|active| PROFILES.iter().position(|(_, p)| *p == active));
        let percentage = self.interface.as_ref().and_then(|g| {
            g.switch(
                "show-battery-percentage",
                tr("Show the battery percentage"),
                "",
            )
        });
        if mode.is_some() || state.battery.is_some() {
            kit::group(ui, look, "", "", |rows| {
                if let Some(mode) = mode {
                    let labels: Vec<&str> = PROFILES.iter().map(|(l, _)| tr(l)).collect();
                    rows.row("power", tr("Power mode"), "", |ui| {
                        let picked = kit::pick(
                            ui,
                            look,
                            "power-mode",
                            tr("Power mode"),
                            &labels,
                            Some(mode),
                            220.0,
                        );
                        if let Some((_, name)) = picked.and_then(|at| PROFILES.get(at)) {
                            set_profile(&self.state, name);
                        }
                    });
                }
                if let Some(battery) = state.battery {
                    rows.row("battery", tr("Battery"), "", |ui| {
                        kit::value(ui, look, &format!("{}%", battery.round() as i64));
                    });
                }
            });
        }
        gs::group(ui, look, "", vec![percentage]);
        if let Some(g) = self.power.as_ref() {
            gs::group(
                ui,
                look,
                tr("Saving power"),
                vec![
                    g.switch("idle-dim", tr("Dim the screen when idle"), ""),
                    g.switch(
                        "power-saver-profile-on-low-battery",
                        tr("Power saver on low battery"),
                        tr("Switch to the power saver mode when the battery is low"),
                    ),
                    self.session.as_ref().and_then(|s| {
                        s.choice(
                            "idle-delay",
                            tr("Turn the screen off after"),
                            &super::privacy::BLANK,
                        )
                    }),
                ],
            );
            gs::group(
                ui,
                look,
                tr("Automatic suspend"),
                vec![
                    g.choice(
                        "sleep-inactive-battery-type",
                        tr("On battery power"),
                        &SUSPEND,
                    ),
                    g.choice(
                        "sleep-inactive-battery-timeout",
                        tr("Suspend after (battery)"),
                        &TIMEOUT,
                    ),
                    g.choice("sleep-inactive-ac-type", tr("Plugged in"), &SUSPEND),
                    g.choice(
                        "sleep-inactive-ac-timeout",
                        tr("Suspend after (plugged in)"),
                        &TIMEOUT,
                    ),
                ],
            );
            gs::group(
                ui,
                look,
                tr("Power button"),
                vec![g.choice(
                    "power-button-action",
                    tr("When the power button is pressed"),
                    &BUTTON,
                )],
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_label_is_translated() {
        for (label, _) in BUTTON.iter().chain(&SUSPEND).chain(&TIMEOUT) {
            assert!(crate::i18n::has_translation(label), "{label}");
        }
        for (label, _) in &PROFILES {
            assert!(crate::i18n::has_translation(label), "{label}");
        }
    }
}
