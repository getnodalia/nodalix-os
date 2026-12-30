//! Updates, a client of the session service `com.nodalix.Settings`, which keeps running when
//! Settings closes and does the privileged work through its own helper.

use std::sync::Arc;

use ajustes_core::updates::{Schedule, UpdateState};
use gio::prelude::*;
use glib::variant::ToVariant;
use nodalix_nui::theme::Look;
use nodalix_nui::ui::{self, Ui};

use crate::app::{Cx, Page};
use crate::bg::{Bg, Live};
use crate::i18n::tr;
use crate::kit;

const BUS: &str = "com.nodalix.Settings";
const PATH: &str = "/com/nodalix/Settings";
const INTERFACE: &str = "com.nodalix.Settings1";

#[derive(Default)]
struct State {
    // The log can be 24,000 characters. Share the snapshot across frames.
    update: Arc<UpdateState>,
    /// A reading arrived at least once.
    read: bool,
    /// The service did not answer.
    missing: bool,
    /// A retry after a failed reading is already scheduled.
    retry_pending: bool,
    /// Cover the gap before the service acknowledges a button press.
    submitting: bool,
    /// Keep buttons disabled until the read following a write completes.
    verifying: bool,
    /// Coalesce bursts of Changed signals into one trailing read.
    reading: bool,
    read_again: bool,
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

fn service_missing(live: &Live<State>, detail: &str) {
    eprintln!("com.nodalix.Settings: {detail}");
    live.set(|s| s.missing = true);
}

async fn refresh(live: &Live<State>, proxy: &gio::DBusProxy) {
    {
        let mut state = live.get();
        if state.reading {
            state.read_again = true;
            return;
        }
        state.reading = true;
    }
    loop {
        let result = match proxy
            .call_future("GetUpdates", None, gio::DBusCallFlags::NONE, 10_000)
            .await
        {
            Ok(reply) => reply
                .get::<(String,)>()
                .ok_or_else(|| "Invalid GetUpdates reply".to_owned())
                .and_then(|(json,)| UpdateState::parse(&json).map_err(|e| e.to_string())),
            Err(error) => Err(error.to_string()),
        };
        {
            let mut state = live.get();
            if std::mem::take(&mut state.read_again) {
                continue;
            }
            state.reading = false;
            state.verifying = false;
            match result {
                Ok(update) => {
                    state.update = Arc::new(update);
                    state.read = true;
                    state.missing = false;
                }
                Err(error) => {
                    state.missing = true;
                    drop(state);
                    eprintln!("com.nodalix.Settings: {error}");
                    live.bg.wake();
                    retry(live, proxy);
                    return;
                }
            }
        }
        live.bg.wake();
        break;
    }
}

fn retry(live: &Live<State>, proxy: &gio::DBusProxy) {
    if std::mem::replace(&mut live.get().retry_pending, true) {
        return;
    }
    let (live, proxy) = (live.clone(), proxy.clone());
    glib::spawn_future_local(async move {
        // Attach to the worker's context. A successful signal cancels the need to read again.
        glib::timeout_future_seconds(5).await;
        {
            let mut state = live.get();
            state.retry_pending = false;
            if !state.missing || state.reading {
                return;
            }
        }
        refresh(&live, &proxy).await;
    });
}

/// Follows the service while Settings is open.
fn watch(live: &Live<State>) {
    live.run(|live| async move {
        let proxy = match service().await {
            Ok(proxy) => proxy,
            Err(error) => {
                service_missing(&live, &error.to_string());
                return;
            }
        };
        let again = {
            let live = live.clone();
            move |proxy: gio::DBusProxy| {
                let live = live.clone();
                glib::spawn_future_local(async move { refresh(&live, &proxy).await });
            }
        };
        let on_signal = again.clone();
        proxy.connect_local("g-signal", false, move |args| {
            let proxy: gio::DBusProxy = args.first()?.get().ok()?;
            let signal: String = args.get(2)?.get().ok()?;
            if signal == "Changed" {
                on_signal(proxy);
            }
            None
        });
        // The service can start, stop or restart while Settings is open.
        let owner_state = live.clone();
        proxy.connect_notify_local(Some("g-name-owner"), move |proxy, _| {
            if proxy.name_owner().is_some() {
                again(proxy.clone());
            } else {
                owner_state.set(|s| s.missing = true);
                retry(&owner_state, proxy);
            }
        });
        // Query timers once on opening, then follow Changed, including after authorization.
        let flags = gio::DBusCallFlags::NONE;
        if let Err(error) = proxy
            .call_future("RefreshAutomaticUpdates", None, flags, 2_500)
            .await
        {
            eprintln!("RefreshAutomaticUpdates: {error}");
        }
        refresh(&live, &proxy).await;
        // The proxy lives as long as this task.
        std::future::pending::<()>().await;
    });
}

enum Action {
    Check,
    Install(String),
    Restart,
    Schedule(&'static str, bool),
}

fn call(live: &Live<State>, action: Action) {
    {
        let mut state = live.get();
        let pending = state.submitting || state.verifying;
        if pending || state.missing || !state.read || !state.update.idle() {
            return;
        }
        let installs = matches!(&action, Action::Check | Action::Install(_));
        if state.update.reboot_mandatory && installs {
            return;
        }
        state.submitting = true;
    }
    live.bg.wake();
    live.run(move |live| async move {
        let proxy = match service().await {
            Ok(proxy) => proxy,
            Err(error) => {
                live.bg.toast(error.to_string());
                live.set(|s| s.submitting = false);
                return;
            }
        };
        let (method, args, timeout) = match action {
            Action::Check => ("CheckUpdates", None, -1),
            Action::Install(kind) => ("StartUpdate", Some((kind,).to_variant()), -1),
            Action::Restart => ("Restart", None, -1),
            // Allow time for Polkit, systemd and the service's verification.
            Action::Schedule(kind, on) => {
                let args = (kind, on).to_variant();
                ("SetAutomaticUpdate", Some(args), 300_000)
            }
        };
        if let Err(mut error) = proxy
            .call_future(method, args.as_ref(), gio::DBusCallFlags::NONE, timeout)
            .await
        {
            gio::DBusError::strip_remote_error(&mut error);
            live.bg.toast(error.message().to_string());
        }
        // Never assume authorization succeeded, and never retry a write.
        live.get().verifying = true;
        refresh(&live, &proxy).await;
        live.set(|s| s.submitting = false);
    });
}

const SCHEDULES: [(&str, &str); 4] = [
    ("nodalix", "Nodalix OS"),
    ("system", "Programs and kernel"),
    ("flatpak", "Flatpak apps"),
    ("firmware", "Firmware"),
];

fn schedule_detail(kind: &str, row: &Schedule) -> &'static str {
    if !row.owned && row.selected() {
        tr("Authorized by another user")
    } else if !row.available {
        tr("Not installed")
    } else if row.partial {
        tr("Incomplete schedule")
    } else if row.enabled && row.retrying {
        tr("Postponed. The system will try again.")
    } else if row.enabled && !row.active {
        tr("The timer is not running")
    } else if row.enabled && !matches!(row.last_result.as_str(), "" | "success") {
        tr("Last attempt failed. Check the update log.")
    } else if kind == "firmware" {
        tr("Weekly")
    } else {
        tr("Daily")
    }
}

fn schedules(ui: &mut Ui, look: &Look, update: &UpdateState, idle: bool) -> Option<Action> {
    let mut action = None;
    let supported = |(kind, _): &(&str, &str)| update.automatic.contains_key(*kind);
    if SCHEDULES.iter().any(supported) {
        kit::group(
            ui,
            look,
            tr("Automatic updates"),
            tr("Authorize once to install future updates without another prompt. No automatic restarts. Review AUR packages manually."),
            |rows| {
                for (kind, name) in SCHEDULES {
                    let Some(row) = update.automatic.get(kind) else {
                        continue;
                    };
                    let title = tr(name);
                    let detail = schedule_detail(kind, row);
                    rows.row(source_icon(kind), title, detail, |ui| {
                        ui.add_enabled_ui(idle && row.editable(), |ui| {
                            if row.repairable() && kit::button(ui, look, tr("Repair")).clicked() {
                                action = Some(Action::Schedule(kind, true));
                            }
                            if let Some(on) = kit::switch(ui, look, row.selected(), title) {
                                action = Some(Action::Schedule(kind, on));
                            }
                        });
                    });
                }
            },
        );
    }
    if !update.automatic_error.is_empty() {
        kit::banner(ui, look, &update.automatic_error);
    }
    action
}

fn source_icon(kind: &str) -> &'static str {
    match kind {
        "firmware" => "database",
        "flatpak" => "package",
        "apps" => "grid",
        _ => "settings",
    }
}

pub struct Updates {
    state: Live<State>,
    show_log: bool,
}

impl Updates {
    pub fn new(bg: &Bg) -> Self {
        let state = Live::new(bg, State::default());
        watch(&state);
        Self {
            state,
            show_log: false,
        }
    }

    fn log(&mut self, ui: &mut Ui, look: &Look, log: &str) {
        let label = tr("Show the update log");
        let icon = if self.show_log {
            "chevron-down"
        } else {
            "chevron-right"
        };
        let mut toggle = false;
        kit::group(ui, look, "", "", |rows| {
            toggle = rows.link(icon, label, "").clicked();
        });
        if toggle {
            self.show_log = !self.show_log;
        }
        if !self.show_log {
            return;
        }
        ui::Frame::NONE
            .fill(look.color(look.palette.surface_sunken))
            .corner_radius(10)
            .inner_margin(12)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui::ScrollArea::vertical()
                    .id_salt("update log")
                    .max_height(220.0)
                    // Follow the end of the log while an update runs.
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add(
                            ui::Label::new(
                                ui::RichText::new(log)
                                    .font(ui::FontId::monospace(12.0))
                                    .color(look.ink()),
                            )
                            .wrap(),
                        );
                    });
            });
    }
}

impl Page for Updates {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look = cx.look;
        let (update, read, missing, submitting) = {
            let state = self.state.get();
            (
                state.update.clone(),
                state.read,
                state.missing,
                state.submitting || state.verifying,
            )
        };
        let answered = read && !missing;
        let working = submitting || (answered && !update.idle());
        let ready = answered && !working && !update.reboot_mandatory;

        let mut restart = false;
        if update.reboot_required {
            let reason = if update.reboot_reason.is_empty() {
                tr("Restart to finish the update")
            } else {
                &update.reboot_reason
            };
            kit::banner(ui, look, reason);
            ui.add_enabled_ui(answered && !working, |ui| {
                restart = kit::primary(ui, look, tr("Restart")).clicked();
            });
        }

        let title = if missing {
            tr("The update service is not running. It starts with your session; sign out and in again if this stays.")
        } else if read {
            update.message.as_str()
        } else {
            "…"
        };
        let mut detail = Vec::new();
        if answered {
            if !update.identity.is_empty() {
                detail.push(update.identity.clone());
            }
            if !update.checked_at.is_empty() {
                detail.push(format!("{} {}", tr("Last checked"), update.checked_at));
            }
        }
        kit::group(ui, look, tr("Status"), "", |rows| {
            rows.row("refresh", title, &detail.join(" · "), |ui| {
                if working {
                    kit::spinner(ui, look);
                }
            });
        });

        let mut check = false;
        let mut update_all = false;
        ui.horizontal(|ui| {
            ui.add_enabled_ui(ready, |ui| {
                check = kit::button(ui, look, tr("Check for updates")).clicked();
                update_all = kit::primary(ui, look, tr("Update everything")).clicked();
            });
        });

        let mut one = None;
        if !update.sources.is_empty() {
            kit::group(ui, look, tr("Sources"), "", |rows| {
                for source in &update.sources {
                    let detail = if source.available {
                        source.detail.as_str()
                    } else {
                        tr("Not installed")
                    };
                    rows.row(source_icon(&source.kind), &source.title, detail, |ui| {
                        if source.available {
                            ui.add_enabled_ui(ready, |ui| {
                                let pressed = kit::button(ui, look, tr("Update"));
                                let name = format!("{}: {}", tr("Update"), source.title);
                                ui.ctx().accesskit_node_builder(pressed.id, |node| {
                                    node.set_label(name);
                                });
                                if pressed.clicked() {
                                    one = Some(source.kind.clone());
                                }
                            });
                        }
                    });
                }
            });
        }
        if let Some(action) = schedules(ui, look, &update, answered && !working) {
            call(&self.state, action);
        }
        if !update.log.is_empty() {
            self.log(ui, look, &update.log);
        }

        if check {
            call(&self.state, Action::Check);
        }
        if update_all {
            call(&self.state, Action::Install("all".to_owned()));
        }
        if let Some(kind) = one {
            call(&self.state, Action::Install(kind));
        }
        if restart {
            call(&self.state, Action::Restart);
        }
    }
}
