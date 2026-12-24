//! Online accounts, from GNOME Online Accounts: the accounts that are set up, whether one needs
//! attention, and removing one. Adding an account is the provider's own sign-in, which stays in
//! the sign-in window of GNOME's online accounts library.

use std::collections::HashMap;

use nodalix_nui::ui::Ui;
use nodalix_nui::widgets;

use crate::app::{Cx, Page};
use crate::bg::{Bg, Live};
use crate::bus;
use crate::i18n::tr;
use crate::kit;

const GOA: &str = "org.gnome.OnlineAccounts";
const GOA_PATH: &str = "/org/gnome/OnlineAccounts";
const ACCOUNT: &str = "org.gnome.OnlineAccounts.Account";

#[derive(Clone, Debug, PartialEq, Eq)]
struct Account {
    path: String,
    provider: String,
    kind: String,
    identity: String,
    attention: bool,
}

type Interfaces = HashMap<String, HashMap<String, glib::Variant>>;

/// The accounts in a `GetManagedObjects` reply.
fn parse(reply: &glib::Variant) -> Vec<Account> {
    let Some((objects,)) = reply.get::<(HashMap<glib::variant::ObjectPath, Interfaces>,)>() else {
        return Vec::new();
    };
    let mut out: Vec<Account> = objects
        .into_iter()
        .filter_map(|(path, interfaces)| {
            let props = interfaces.get(ACCOUNT)?;
            let text = |key: &str| {
                props
                    .get(key)
                    .and_then(|v| v.str().map(str::to_owned))
                    .unwrap_or_default()
            };
            Some(Account {
                path: path.to_string(),
                provider: text("ProviderName"),
                kind: text("ProviderType"),
                identity: {
                    let shown = text("PresentationIdentity");
                    if shown.is_empty() {
                        text("Identity")
                    } else {
                        shown
                    }
                },
                attention: props
                    .get("AttentionNeeded")
                    .and_then(|v| v.get::<bool>())
                    .unwrap_or(false),
            })
        })
        .collect();
    out.sort_by(|a, b| (&a.provider, &a.identity).cmp(&(&b.provider, &b.identity)));
    out
}

/// The program that signs in to Google, Microsoft and the others: the sign-in is a browser flow
/// that only GNOME's online accounts library can run, and that library ships its own window.
const ADD_ACCOUNT: &str = "gnome-online-accounts-gtk";

/// The full path of `name` in the directories of `path` (a `PATH` value), if it is there and
/// can be run.
fn find_program(name: &str, path: &std::ffi::OsStr) -> Option<std::path::PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    std::env::split_paths(path)
        .map(|dir| dir.join(name))
        .find(|candidate| {
            std::fs::metadata(candidate)
                .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
                .unwrap_or(false)
        })
}

#[derive(Clone, Default)]
enum State {
    #[default]
    Looking,
    Missing,
    Read(Vec<Account>),
}

async fn read(live: &Live<State>) {
    let found = async {
        let connection = bus::session().await?;
        let reply = bus::call(
            &connection,
            GOA,
            GOA_PATH,
            "org.freedesktop.DBus.ObjectManager",
            "GetManagedObjects",
            None,
        )
        .await
        .ok()?;
        Some(parse(&reply))
    }
    .await;
    let state = found.map_or(State::Missing, State::Read);
    live.set(|s| *s = state);
}

fn remove(live: &Live<State>, path: String) {
    live.run(move |live| async move {
        let Some(connection) = bus::session().await else {
            return;
        };
        if let Err(error) = bus::call(&connection, GOA, &path, ACCOUNT, "Remove", None).await {
            live.bg.toast(error.message().to_string());
        }
        read(&live).await;
    });
}

pub struct Accounts {
    state: Live<State>,
    /// The sign-in program, if the system has it.
    add: Option<std::path::PathBuf>,
}

impl Accounts {
    pub fn new(bg: &Bg) -> Self {
        let state = Live::new(bg, State::Looking);
        state.run(|live| async move { read(&live).await });
        Self {
            state,
            add: std::env::var_os("PATH").and_then(|path| find_program(ADD_ACCOUNT, &path)),
        }
    }

    fn open_sign_in(&self, program: &std::path::Path) {
        match std::process::Command::new(program).spawn() {
            // A child that is never waited for stays a zombie after it exits. A short-lived
            // thread waits for it, so the window never does.
            Ok(mut child) => {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
            }
            Err(error) => self.state.bg.toast(format!(
                "{}: {error}",
                tr("Could not open the sign-in window")
            )),
        }
    }
}

impl Page for Accounts {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look = cx.look;
        let state = self.state.get().clone();
        let mut forget = None;
        let icons = &mut cx.parts.icons;
        kit::group(ui, look, tr("Accounts"), "", |rows| match &state {
            State::Looking => {
                rows.row("users", tr("Looking for accounts…"), "", |ui| {
                    kit::spinner(ui, look);
                });
            }
            State::Missing => {
                rows.row(
                    "warning",
                    tr("The accounts service is not available"),
                    "",
                    |_| {},
                );
            }
            State::Read(accounts) if accounts.is_empty() => {
                rows.row("users", tr("No online accounts"), "", |_| {});
            }
            State::Read(accounts) => {
                for account in accounts {
                    let mut subtitle = account.identity.clone();
                    if account.attention {
                        subtitle.push_str(" · ");
                        subtitle.push_str(tr("Sign in again"));
                    }
                    let art = |ui: &mut Ui, rect| {
                        // GNOME's `goa-account-<type>` picture when the theme has one.
                        if !icons.paint(ui, rect, &format!("goa-account-{}", account.kind)) {
                            widgets::icon(ui, rect, "users", look.quiet());
                        }
                    };
                    rows.row_art(art, &account.provider, &subtitle, |ui| {
                        let name = format!("{}: {}", tr("Remove account"), account.identity);
                        if kit::icon_button(ui, look, "delete", &name).clicked() {
                            forget = Some(account.clone());
                        }
                    });
                }
            }
        });
        // Without the sign-in program the row is not shown: a button that does nothing is worse
        // than none.
        if let Some(program) = self.add.clone() {
            let mut open = false;
            kit::group(ui, look, "", "", |rows| {
                open = rows
                    .link(
                        "plus",
                        tr("Add an account"),
                        tr("Sign in to Google, Nextcloud, Microsoft and others"),
                    )
                    .clicked();
            });
            if open {
                self.open_sign_in(&program);
            }
        }
        if let Some(account) = forget {
            let live = self.state.clone();
            cx.confirm(
                tr("Remove this account?"),
                format!("{} · {}", account.provider, account.identity),
                tr("Remove"),
                move || remove(&live, account.path),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn finds_a_program_in_the_path_only_when_it_can_be_run() {
        let dir = std::env::temp_dir().join(format!("ajustes-find-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let tool = dir.join("a-tool");
        std::fs::write(&tool, "#!/bin/sh\n").unwrap();
        let path = std::env::join_paths([std::path::Path::new("/nonexistent"), &dir]).unwrap();
        // Not executable yet.
        assert_eq!(find_program("a-tool", &path), None);
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(find_program("a-tool", &path), Some(tool.clone()));
        assert_eq!(find_program("another-tool", &path), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
