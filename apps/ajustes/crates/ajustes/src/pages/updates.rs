//! Updates, a client of the session service `com.nodalix.Settings`, which keeps running when
//! Settings closes and does the privileged work through its own helper.

use ajustes_core::updates::UpdateState;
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
    update: UpdateState,
    /// A reading arrived at least once.
    read: bool,
    /// The service did not answer.
    missing: bool,
    /// A retry after a failed reading is already scheduled.
    retry_pending: bool,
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
    let failed = match proxy
        .call_future("GetUpdates", None, gio::DBusCallFlags::NONE, 10_000)
        .await
    {
        Ok(reply) => {
            let json = reply
                .child_value(0)
                .str()
                .map(str::to_owned)
                .unwrap_or_default();
            match UpdateState::parse(&json) {
                Ok(update) => {
                    live.set(|s| {
                        s.update = update;
                        s.read = true;
                        s.missing = false;
                    });
                    return;
                }
                Err(error) => error.to_string(),
            }
        }
        Err(error) => error.to_string(),
    };
    // A reading failed on a proxy that exists: say so, and try again shortly, since nothing
    // else would bring the page back if the service answers a moment later.
    service_missing(live, &failed);
    if std::mem::replace(&mut live.get().retry_pending, true) {
        return;
    }
    let (live, proxy) = (live.clone(), proxy.clone());
    glib::timeout_add_seconds_local_once(5, move || {
        live.get().retry_pending = false;
        glib::spawn_future_local(async move { refresh(&live, &proxy).await });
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
        proxy.connect_notify_local(Some("g-name-owner"), move |proxy, _| {
            if proxy.name_owner().is_some() {
                again(proxy.clone());
            }
        });
        refresh(&live, &proxy).await;
        // The proxy lives as long as this task.
        std::future::pending::<()>().await;
    });
}

fn call(live: &Live<State>, method: &'static str, argument: Option<String>) {
    live.run(move |live| async move {
        let Ok(proxy) = service().await else {
            return;
        };
        let args = argument.map(|a| (a,).to_variant());
        if let Err(mut error) = proxy
            .call_future(method, args.as_ref(), gio::DBusCallFlags::NONE, -1)
            .await
        {
            // The service words its own refusals ("Ya hay una operación en curso").
            gio::DBusError::strip_remote_error(&mut error);
            live.bg.toast(error.message().to_string());
        }
        refresh(&live, &proxy).await;
    });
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
        let (update, read, missing) = {
            let state = self.state.get();
            (state.update.clone(), state.read, state.missing)
        };
        let answered = read && !missing;
        let working = answered && !update.idle();
        let ready = answered && !working && !update.reboot_mandatory;

        let mut restart = false;
        if update.reboot_required {
            let reason = if update.reboot_reason.is_empty() {
                tr("Restart to finish the update")
            } else {
                &update.reboot_reason
            };
            kit::banner(ui, look, reason);
            restart = kit::primary(ui, look, tr("Restart")).clicked();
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
        if !update.log.is_empty() {
            self.log(ui, look, &update.log);
        }

        if check {
            call(&self.state, "CheckUpdates", None);
        }
        if update_all {
            call(&self.state, "StartUpdate", Some("all".to_owned()));
        }
        if let Some(kind) = one {
            call(&self.state, "StartUpdate", Some(kind));
        }
        if restart {
            call(&self.state, "Restart", None);
        }
    }
}
