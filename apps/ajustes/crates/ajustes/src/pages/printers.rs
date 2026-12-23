//! Printers: the ones CUPS knows, whether each is ready, the default, a test page, finding
//! printers on the network, adding one by address and removing one. Setting up goes through
//! `lpadmin` with a driverless (IPP Everywhere) queue; what needs a driver is told, not hidden.

use std::collections::HashSet;

use ajustes_core::printers::{self, Found, Printer, State as Status};
use nodalix_nui::theme::Look;
use nodalix_nui::ui::Ui;

use crate::app::{Cx, Page};
use crate::bg::{Bg, Every, Live};
use crate::cmd::{run, run_full};
use crate::i18n::tr;
use crate::kit;

/// The state of a printer changes while the page is open (a job finishes).
const REFRESH_SECONDS: f64 = 8.0;

/// Changes the print system's setup: as the person first, and through `pkexec` (which asks for
/// the password) if CUPS says they may not. The error text is what the tool said.
async fn run_admin(argv: &[&str]) -> Result<(), String> {
    let (ok, err) = run_full(argv).await;
    if ok {
        return Ok(());
    }
    let lower = err.to_lowercase();
    let denied = [
        "forbidden",
        "unauthorized",
        "not authorized",
        "permission denied",
    ]
    .iter()
    .any(|w| lower.contains(w));
    if !denied {
        return Err(err);
    }
    // The elevated tool is looked up in the system folder, never along the user's PATH.
    let tool = format!("/usr/bin/{}", argv.first().copied().unwrap_or_default());
    let mut elevated = vec!["pkexec", tool.as_str()];
    elevated.extend_from_slice(argv.get(1..).unwrap_or_default());
    let (ok, err) = run_full(&elevated).await;
    if ok {
        Ok(())
    } else {
        Err(err)
    }
}

fn state_text(state: Status) -> &'static str {
    match state {
        Status::Idle => "Ready",
        Status::Printing => "Printing",
        Status::Disabled => "Not available",
    }
}

#[derive(Default)]
struct State {
    /// `None` until CUPS was asked.
    printers: Option<Vec<Printer>>,
    searching: bool,
    /// What the search found; `None` before one ran, an error when it cannot run.
    found: Option<Result<Vec<Found>, ()>>,
    /// The addresses being set up.
    adding: HashSet<String>,
}

async fn load(live: &Live<State>) {
    // `lpstat` fails when CUPS is not running, and also when there is no printer.
    let list = run(&["lpstat", "-p"]).await;
    let found = match list {
        Some(list) => {
            let default = run(&["lpstat", "-d"]).await.unwrap_or_default();
            printers::parse(&list, &default)
        }
        None => Vec::new(),
    };
    live.set(|s| s.printers = Some(found));
}

fn make_default(live: &Live<State>, name: String) {
    live.run(move |live| async move {
        if run(&["lpoptions", "-d", &name]).await.is_none() {
            live.bg.toast(tr("Could not change the default printer"));
        }
        load(&live).await;
    });
}

fn remove(live: &Live<State>, name: String) {
    live.run(move |live| async move {
        if run_admin(&["lpadmin", "-x", &name]).await.is_err() {
            live.bg.toast(tr("The printer could not be removed"));
        }
        load(&live).await;
    });
}

fn test_page(live: &Live<State>, name: String) {
    live.run(move |live| async move {
        let ok = run(&["lp", "-d", &name, "/usr/share/cups/data/testprint"])
            .await
            .is_some();
        live.bg.toast(tr(if ok {
            "Test page sent"
        } else {
            "The test page could not be sent"
        }));
    });
}

/// Sets up a printer at `uri` as a driverless queue and says how it went.
fn add_printer(live: &Live<State>, title: &str, uri: String) {
    let title: String = title.chars().filter(|c| !c.is_control()).take(80).collect();
    let taken: Vec<String> = live
        .get()
        .printers
        .iter()
        .flatten()
        .map(|p| p.name.clone())
        .collect();
    let name = printers::queue_name(&title, &taken);
    live.set(|s| {
        s.adding.insert(uri.clone());
    });
    live.run(move |live| async move {
        let result = run_admin(&[
            "lpadmin",
            "-p",
            &name,
            "-E",
            "-v",
            &uri,
            "-m",
            "everywhere",
            "-D",
            &title,
        ])
        .await;
        live.bg.toast(tr(match result {
            Ok(()) => "Printer added",
            Err(_) => "The printer could not be set up; it may need a driver",
        }));
        load(&live).await;
        live.set(|s| {
            s.adding.remove(&uri);
        });
    });
}

fn search(live: &Live<State>) {
    live.set(|s| s.searching = true);
    live.run(|live| async move {
        let output = run(&[
            "ippfind",
            "-T",
            "4",
            "_ipp._tcp",
            "-x",
            "echo",
            "{service_name}|{}",
            ";",
        ])
        .await;
        let found = output.map(|o| printers::parse_found(&o)).ok_or(());
        live.set(|s| {
            s.searching = false;
            s.found = Some(found);
        });
    });
}

pub struct Printers {
    state: Live<State>,
    every: Every,
    address: String,
}

impl Printers {
    pub fn new(bg: &Bg) -> Self {
        Self {
            state: Live::new(bg, State::default()),
            every: Every::default(),
            address: String::new(),
        }
    }

    fn list(&self, ui: &mut Ui, cx: &mut Cx<'_>, printers: &[Printer]) {
        let look = cx.look;
        let mut forget = None;
        kit::group(ui, look, tr("Printers"), "", |rows| {
            if printers.is_empty() {
                rows.row(
                    "print",
                    tr("No printers set up"),
                    tr("Add one with the button below"),
                    |_| {},
                );
            }
            for printer in printers {
                let title = printer.title();
                let mut subtitle = tr(state_text(printer.state)).to_owned();
                if printer.is_default {
                    subtitle.push_str(" · ");
                    subtitle.push_str(tr("Default"));
                }
                rows.row("print", &title, &subtitle, |ui| {
                    if !printers::is_valid_name(&printer.name) {
                        return;
                    }
                    if printer.state != Status::Disabled
                        && kit::button(ui, look, tr("Test page")).clicked()
                    {
                        test_page(&self.state, printer.name.clone());
                    }
                    let bin = format!("{}: {title}", tr("Remove the printer"));
                    if kit::icon_button(ui, look, "delete", &bin).clicked() {
                        forget = Some((printer.name.clone(), title.clone()));
                    }
                    if !printer.is_default && kit::button(ui, look, tr("Make default")).clicked() {
                        make_default(&self.state, printer.name.clone());
                    }
                });
            }
        });
        if let Some((name, title)) = forget {
            let live = self.state.clone();
            cx.confirm(tr("Remove this printer?"), title, tr("Remove"), move || {
                remove(&live, name);
            });
        }
    }

    /// Search for printers on the network, and add one by its address.
    fn add(&mut self, ui: &mut Ui, look: &Look) {
        let (searching, found, adding) = {
            let state = self.state.get();
            (state.searching, state.found.clone(), state.adding.clone())
        };
        let note = match &found {
            Some(Err(())) => tr("Searching is not available on this system"),
            Some(Ok(list)) if list.is_empty() => tr("No printers found"),
            _ => tr("Printers on your network that can be used without a driver"),
        };
        kit::group(ui, look, tr("Add a printer"), "", |rows| {
            rows.row("search", tr("Look for printers"), note, |ui| {
                if searching {
                    kit::spinner(ui, look);
                }
                ui.add_enabled_ui(!searching, |ui| {
                    if kit::button(ui, look, tr("Search")).clicked() {
                        search(&self.state);
                    }
                });
            });
            for printer in found.iter().flatten().flatten() {
                rows.row("print", &printer.name, &printer.uri, |ui| {
                    ui.add_enabled_ui(!adding.contains(&printer.uri), |ui| {
                        let pressed = kit::primary(ui, look, tr("Add"));
                        let name = format!("{}: {}", tr("Add"), printer.name);
                        ui.ctx()
                            .accesskit_node_builder(pressed.id, |node| node.set_label(name));
                        if pressed.clicked() {
                            add_printer(&self.state, &printer.name, printer.uri.clone());
                        }
                    });
                });
            }
        });
        let uri = printers::normalize_address(&self.address);
        let address = &mut self.address;
        let mut add = false;
        kit::group(ui, look, "", "", |rows| {
            rows.row(
                "globe",
                tr("Address (for example 192.168.1.20)"),
                "",
                |ui| {
                    let ready = uri.as_ref().is_some_and(|u| !adding.contains(u));
                    ui.add_enabled_ui(ready, |ui| {
                        add = kit::button(ui, look, tr("Add")).clicked();
                    });
                    let field = kit::entry(ui, look, address, tr("Address"), false);
                    add |= ready
                        && field.lost_focus()
                        && ui.input(|i| i.key_pressed(nodalix_nui::ui::Key::Enter));
                },
            );
        });
        if let (true, Some(uri)) = (add, uri) {
            let title = self.address.trim().to_owned();
            add_printer(&self.state, &title, uri);
        }
    }
}

impl Page for Printers {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look = cx.look;
        if self.every.due(ui.ctx(), REFRESH_SECONDS) {
            self.state.refresh(|live| async move { load(&live).await });
        }
        let printers = self.state.get().printers.clone();
        if let Some(printers) = printers {
            self.list(ui, cx, &printers);
        }
        self.add(ui, look);
    }
}
