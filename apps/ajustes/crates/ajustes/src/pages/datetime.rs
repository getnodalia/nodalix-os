//! Date and time: automatic time, time zone and how the clock is shown.

use gio::prelude::*;
use glib::variant::ToVariant;
use nodalix_nui::ui::{Key, Ui};

use crate::app::{Cx, Page};
use crate::bg::{Bg, Live};
use crate::gs::{self, s};
use crate::i18n::tr;
use crate::{bus, kit};

const TIMEDATE: &str = "org.freedesktop.timedate1";
const TIMEDATE_PATH: &str = "/org/freedesktop/timedate1";
const ZONES: &str = "/usr/share/zoneinfo/zone1970.tab";

const FORMAT: [(&str, gs::Val); 2] = [s("24 hours", "24h"), s("AM/PM", "12h")];

/// The time zone names in a `zone1970.tab`: the third column of every line that is not a
/// comment, sorted.
pub fn parse_zones(table: &str) -> Vec<String> {
    let mut zones: Vec<String> = table
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split('\t').nth(2))
        .map(str::to_owned)
        .collect();
    zones.sort();
    zones.dedup();
    zones
}

/// A zone name is `Region/City` with letters, digits and `_+-/` only; anything else is never
/// sent to the system.
pub fn plausible_zone(zone: &str) -> bool {
    !zone.is_empty()
        && zone.len() <= 64
        && !zone.starts_with('/')
        && !zone.contains("..")
        && zone
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_+-/".contains(c))
}

#[derive(Default)]
struct State {
    /// `None` until the service was asked.
    available: Option<bool>,
    ntp: bool,
    can_ntp: bool,
    zone: String,
}

async fn service() -> Option<gio::DBusProxy> {
    bus::proxy(gio::BusType::System, TIMEDATE, TIMEDATE_PATH, TIMEDATE).await
}

async fn read(live: &Live<State>, proxy: &gio::DBusProxy) {
    let all = bus::properties(&proxy.connection(), TIMEDATE, TIMEDATE_PATH, TIMEDATE).await;
    live.set(|s| {
        s.available = Some(all.is_some());
        let Some(all) = &all else {
            return;
        };
        let flag = |name: &str| all.get(name).and_then(|v| v.get::<bool>()).unwrap_or(false);
        s.ntp = flag("NTP");
        s.can_ntp = flag("CanNTP");
        s.zone = all
            .get("Timezone")
            .and_then(|v| v.str().map(str::to_owned))
            .unwrap_or_default();
    });
}

fn watch(live: &Live<State>) {
    live.run(|live| async move {
        let Some(proxy) = service().await else {
            live.set(|s| s.available = Some(false));
            return;
        };
        read(&live, &proxy).await;
        // The proxy forgets its properties when the service exits and says so; asking again
        // would start the service for nothing, so only a live service is read.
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

/// Asks the service to change something, then reads what is really there.
fn change(live: &Live<State>, method: &'static str, args: impl ToVariant + Send + 'static) {
    live.run(move |live| async move {
        let Some(proxy) = service().await else {
            return;
        };
        let args = args.to_variant();
        if let Err(error) = proxy
            .call_future(method, Some(&args), gio::DBusCallFlags::NONE, -1)
            .await
        {
            live.bg.toast(error.message().to_string());
        }
        read(&live, &proxy).await;
    });
}

pub struct DateTime {
    state: Live<State>,
    zones: Vec<String>,
    /// The zone being typed, and the stored one it was taken from.
    zone: String,
    saved: String,
    automatic: Option<gs::Gs>,
    interface: Option<gs::Gs>,
}

impl DateTime {
    pub fn new(bg: &Bg) -> Self {
        let state = Live::new(bg, State::default());
        watch(&state);
        Self {
            state,
            zones: std::fs::read_to_string(ZONES)
                .map(|t| parse_zones(&t))
                .unwrap_or_default(),
            zone: String::new(),
            saved: String::new(),
            automatic: gs::open("org.gnome.desktop.datetime"),
            interface: gs::open("org.gnome.desktop.interface"),
        }
    }

    fn system(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look = cx.look;
        let (available, ntp, can_ntp, zone) = {
            let state = self.state.get();
            (
                state.available,
                state.ntp,
                state.can_ntp,
                state.zone.clone(),
            )
        };
        if zone != self.saved {
            self.zone.clone_from(&zone);
            self.saved = zone;
        }
        let ready = available == Some(true);
        let subtitle = if available == Some(false) {
            tr("The time service is not available.")
        } else {
            tr("Set the clock from the internet")
        };
        let mut apply = false;
        let mut automatic = None;
        let text = &mut self.zone;
        let saved = &self.saved;
        let zones = &self.zones;
        kit::group(ui, look, "", "", |rows| {
            automatic = kit::switch_row(
                rows,
                "wifi",
                tr("Automatic date and time"),
                subtitle,
                ntp,
                ready && can_ntp,
            );
            rows.row("clock", tr("Time zone"), "", |ui| {
                let valid = ready && *text != *saved && zones.contains(text);
                ui.add_enabled_ui(valid, |ui| {
                    apply = kit::button(ui, look, tr("Apply")).clicked();
                });
                ui.add_enabled_ui(ready, |ui| {
                    let field = kit::entry(ui, look, text, tr("Time zone"), false);
                    apply |= valid && field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                });
            });
        });
        if let Some(on) = automatic {
            change(&self.state, "SetNTP", (on, true));
        }
        if apply && plausible_zone(&self.zone) && self.zones.contains(&self.zone) {
            change(&self.state, "SetTimezone", (self.zone.clone(), true));
        }
    }
}

impl Page for DateTime {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        self.system(ui, cx);
        let look = cx.look;
        if let Some(g) = &self.automatic {
            gs::group(
                ui,
                look,
                "",
                vec![g.switch(
                    "automatic-timezone",
                    tr("Automatic time zone"),
                    tr("Use your location to set the time zone"),
                )],
            );
        }
        if let Some(g) = &self.interface {
            gs::group(
                ui,
                look,
                tr("Clock"),
                vec![
                    g.choice("clock-format", tr("Clock format"), &FORMAT),
                    g.switch("clock-show-seconds", tr("Show seconds"), ""),
                    g.switch("clock-show-date", tr("Show the date"), ""),
                    g.switch("clock-show-weekday", tr("Show the weekday"), ""),
                ],
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_zone_names_of_a_zone_table() {
        let table = "# comment\nES\t+4024+00341\tEurope/Madrid\tMainland\nES\t+2806-01524\tAtlantic/Canary\tCanary\nFR\t+4852+00220\tEurope/Paris\n";
        assert_eq!(
            parse_zones(table),
            ["Atlantic/Canary", "Europe/Madrid", "Europe/Paris"]
        );
    }

    #[test]
    fn only_plausible_zone_names_pass() {
        assert!(plausible_zone("Europe/Madrid"));
        assert!(plausible_zone("America/Argentina/Buenos_Aires"));
        assert!(plausible_zone("Etc/GMT+5"));
        for bad in ["", "/etc/passwd", "../x", "a b", "a;b", "Europe/Madrid\n"] {
            assert!(!plausible_zone(bad), "{bad:?}");
        }
    }

    #[test]
    fn every_label_is_translated() {
        for (label, _) in &FORMAT {
            assert!(crate::i18n::has_translation(label), "{label}");
        }
    }
}
