//! Users: this account's name, picture, type and password, and the other accounts on the
//! computer, through AccountsService. Changes that need an administrator ask polkit, which shows
//! the system's own password prompt.

use ajustes_core::users::{self, AccountKind, Problem};
use glib::variant::ToVariant;
use nodalix_nui::dialogs::{heading, sheet};
use nodalix_nui::theme::Look;
use nodalix_nui::ui::{self, vec2, ColorImage, Id, Sense, TextureHandle, TextureOptions, Ui};
use nodalix_nui::{forms, widgets};

use crate::app::{Cx, Page};
use crate::bg::{Bg, Live};
use crate::i18n::tr;
use crate::{bus, cmd, kit, thumbs};

/// The side of the account's picture.
const AVATAR: f32 = 96.0;

const ACCOUNTS: &str = "org.freedesktop.Accounts";
const ACCOUNTS_PATH: &str = "/org/freedesktop/Accounts";
const USER: &str = "org.freedesktop.Accounts.User";

/// "Administrator" or "Standard", from AccountsService's `AccountType`.
fn account_type(kind: i32) -> &'static str {
    AccountKind::from_number(kind).title()
}

/// A D-Bus error's text without the `GDBus.Error:org.…:` prefix the bindings put in front.
fn plain(message: &str) -> String {
    match message.strip_prefix("GDBus.Error:") {
        Some(rest) => rest
            .split_once(": ")
            .map_or(rest, |(_, text)| text)
            .to_owned(),
        None => message.to_owned(),
    }
}

/// Another account on the computer.
#[derive(Clone)]
struct Other {
    path: String,
    user_name: String,
    real: String,
    kind: AccountKind,
    uid: u64,
}

#[derive(Default)]
struct State {
    /// The object path of the signed-in account.
    me: String,
    real: Option<String>,
    user_name: String,
    account: i32,
    picture: Option<ColorImage>,
    others: Option<Vec<Other>>,
    /// An account is being given another type.
    switching: bool,
    changing: bool,
    adding: bool,
    /// Times a password was changed and an account added, so that the form is emptied.
    changed: u64,
    added: u64,
}

/// Calls AccountsService, waiting for polkit if it asks the person.
async fn call(
    path: &str,
    interface: &str,
    method: &str,
    parameters: Option<&glib::Variant>,
) -> Result<glib::Variant, String> {
    let Some(connection) = bus::system().await else {
        return Err(tr("The accounts service is not available").to_owned());
    };
    bus::call_authorised(&connection, ACCOUNTS, path, interface, method, parameters)
        .await
        .map_err(|e| plain(e.message()))
}

/// Sets an account's password. The password is hashed here and only the hash reaches the
/// service; it goes to `openssl` on its standard input, never on a command line.
async fn set_password(path: &str, password: &str) -> Result<(), String> {
    let output = cmd::capture(
        &["openssl", "passwd", "-6", "-stdin"],
        Some(&format!("{password}\n")),
    )
    .await;
    let hash = output.out.trim().to_owned();
    if !output.ok || !hash.starts_with("$6$") {
        return Err(tr("The password could not be prepared").to_owned());
    }
    call(
        path,
        USER,
        "SetPassword",
        Some(&(hash.as_str(), "").to_variant()),
    )
    .await
    .map(|_| ())
}

/// Removes an account, with its files, by its object path: what is done to an account that
/// was just created and could not be given a password.
async fn remove_by_path(path: &str) {
    let Some(connection) = bus::system().await else {
        return;
    };
    let uid = bus::properties(&connection, ACCOUNTS, path, USER)
        .await
        .and_then(|all| all.get("Uid").and_then(|v| v.get::<u64>()));
    if let Some(uid) = uid {
        let _ = delete(uid, true).await;
    }
}

async fn delete(uid: u64, files: bool) -> Result<(), String> {
    call(
        ACCOUNTS_PATH,
        ACCOUNTS,
        "DeleteUser",
        Some(&(uid as i64, files).to_variant()),
    )
    .await
    .map(|_| ())
}

/// The other accounts on the computer: ones the person can switch to a different type or remove.
async fn others(connection: &gio::DBusConnection) -> Vec<Other> {
    let paths = bus::call(
        connection,
        ACCOUNTS,
        ACCOUNTS_PATH,
        ACCOUNTS,
        "ListCachedUsers",
        None,
    )
    .await
    .ok()
    .and_then(|r| r.get::<(Vec<glib::variant::ObjectPath>,)>())
    .map(|(p,)| p)
    .unwrap_or_default();
    let mut found = Vec::new();
    let me = glib::user_name();
    for path in paths {
        let path = path.to_string();
        let Some(all) = bus::properties(connection, ACCOUNTS, &path, USER).await else {
            continue;
        };
        let text = |key: &str| {
            all.get(key)
                .and_then(|v| v.str())
                .unwrap_or_default()
                .to_owned()
        };
        let user_name = text("UserName");
        if user_name.is_empty() || me.to_str() == Some(user_name.as_str()) {
            continue;
        }
        let kind = AccountKind::from_number(
            all.get("AccountType")
                .and_then(|v| v.get::<i32>())
                .unwrap_or(0),
        );
        let uid = all.get("Uid").and_then(|v| v.get::<u64>()).unwrap_or(0);
        found.push(Other {
            real: text("RealName"),
            path,
            user_name,
            kind,
            uid,
        });
    }
    found
}

async fn reload_others(live: &Live<State>) {
    let Some(connection) = bus::system().await else {
        return;
    };
    let found = others(&connection).await;
    live.set(|s| s.others = Some(found));
}

async fn load(live: &Live<State>) {
    let Some(connection) = bus::system().await else {
        return;
    };
    let found = bus::call(
        &connection,
        ACCOUNTS,
        ACCOUNTS_PATH,
        ACCOUNTS,
        "FindUserByName",
        glib::user_name()
            .to_str()
            .map(|n| (n,).to_variant())
            .as_ref(),
    )
    .await
    .ok()
    .and_then(|r| r.get::<(glib::variant::ObjectPath,)>())
    .map(|(p,)| p.to_string());
    let Some(path) = found else { return };
    let Some(all) = bus::properties(&connection, ACCOUNTS, &path, USER).await else {
        return;
    };
    let text = |key: &str| {
        all.get(key)
            .and_then(|v| v.str())
            .unwrap_or_default()
            .to_owned()
    };
    let account = all
        .get("AccountType")
        .and_then(|v| v.get::<i32>())
        .unwrap_or(0);
    let (real, user_name, icon) = (text("RealName"), text("UserName"), text("IconFile"));
    live.set(|s| {
        s.me = path;
        s.real = Some(real);
        s.user_name = user_name;
        s.account = account;
    });
    if !icon.is_empty() {
        let side = (AVATAR * 2.0) as i32;
        let picture =
            gio::spawn_blocking(move || thumbs::cover(std::path::Path::new(&icon), side, side))
                .await
                .ok()
                .flatten();
        live.set(|s| s.picture = picture);
    }
    reload_others(live).await;
}

fn rename(live: &Live<State>, path: String, wanted: String) {
    live.run(move |live| async move {
        match call(
            &path,
            USER,
            "SetRealName",
            Some(&(wanted.as_str(),).to_variant()),
        )
        .await
        {
            Ok(_) => live.set(|s| s.real = Some(wanted)),
            Err(error) => live.bg.toast(error),
        }
    });
}

fn set_type(live: &Live<State>, path: String, kind: AccountKind) {
    live.set(|s| s.switching = true);
    live.run(move |live| async move {
        let result = call(
            &path,
            USER,
            "SetAccountType",
            Some(&(kind.number(),).to_variant()),
        )
        .await;
        if let Err(error) = result {
            live.bg.toast(error);
        }
        reload_others(&live).await;
        live.set(|s| s.switching = false);
    });
}

fn remove(live: &Live<State>, uid: u64, files: bool) {
    live.run(move |live| async move {
        if let Err(error) = delete(uid, files).await {
            live.bg.toast(error);
        }
        reload_others(&live).await;
    });
}

fn change_password(live: &Live<State>, path: String, password: String) {
    live.set(|s| s.changing = true);
    live.run(move |live| async move {
        match set_password(&path, &password).await {
            Ok(()) => {
                live.set(|s| s.changed += 1);
                live.bg.toast(tr("Password changed"));
            }
            Err(error) => live.bg.toast(error),
        }
        live.set(|s| s.changing = false);
    });
}

/// What the form for a new account holds.
#[derive(Default)]
struct New {
    full: String,
    user: String,
    password: String,
    again: String,
    admin: bool,
    /// The person typed a user name of their own, so it no longer follows the full name.
    own_name: bool,
}

fn add(live: &Live<State>, new: &New, kind: AccountKind) {
    let (full_name, user_name) = (new.full.trim().to_string(), new.user.clone());
    let password = new.password.clone();
    live.set(|s| s.adding = true);
    live.run(move |live| async move {
        let created = call(
            ACCOUNTS_PATH,
            ACCOUNTS,
            "CreateUser",
            Some(&(user_name.as_str(), full_name.as_str(), kind.number()).to_variant()),
        )
        .await;
        match created {
            Ok(reply) => {
                let path = reply
                    .get::<(glib::variant::ObjectPath,)>()
                    .map(|(p,)| p.to_string())
                    .unwrap_or_default();
                match set_password(&path, &password).await {
                    Ok(()) => {
                        live.set(|s| s.added += 1);
                        live.bg.toast(tr("Account added"));
                    }
                    Err(error) => {
                        // An account without a password cannot sign in: take it back.
                        remove_by_path(&path).await;
                        live.bg.toast(error);
                    }
                }
            }
            Err(error) => live.bg.toast(error),
        }
        reload_others(&live).await;
        live.set(|s| s.adding = false);
    });
}

/// What the form for a new account says is wrong.
fn problem_text(problem: Problem) -> &'static str {
    match problem {
        Problem::NoUserName => "Enter a user name",
        Problem::BadUserName => {
            "The user name can only have lowercase letters, digits, - and _, and starts with a letter"
        }
        Problem::BadFullName => "The full name cannot have colons or line breaks",
        Problem::NoPassword => "Enter a password",
        Problem::PasswordsDiffer => "The passwords are not the same",
    }
}

pub struct Users {
    state: Live<State>,
    /// The name in the field, and the stored one it was taken from.
    name: String,
    saved: Option<String>,
    picture: Option<TextureHandle>,
    password: String,
    again: String,
    new: New,
    changed: u64,
    added: u64,
    /// The account about to be removed, and the number of its question.
    removing: Option<(Other, Id)>,
}

impl Users {
    pub fn new(bg: &Bg) -> Self {
        let state = Live::new(bg, State::default());
        state.run(|live| async move { load(&live).await });
        Self {
            state,
            name: String::new(),
            saved: None,
            picture: None,
            password: String::new(),
            again: String::new(),
            new: New::default(),
            changed: 0,
            added: 0,
            removing: None,
        }
    }

    /// Takes what arrived from the accounts service into the fields.
    fn sync(&mut self, ui: &Ui) {
        let mut state = self.state.get();
        if state.real != self.saved {
            self.name = state.real.clone().unwrap_or_default();
            self.saved.clone_from(&state.real);
        }
        if let Some(picture) = state.picture.take() {
            self.picture = Some(ui.ctx().load_texture(
                "settings avatar",
                picture,
                TextureOptions::LINEAR,
            ));
        }
        if state.changed != self.changed {
            self.changed = state.changed;
            self.password.clear();
            self.again.clear();
        }
        if state.added != self.added {
            self.added = state.added;
            self.new = New::default();
        }
    }

    fn avatar(&self, ui: &mut Ui, look: &Look) {
        ui.vertical_centered(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(AVATAR, AVATAR), Sense::hover());
            match &self.picture {
                Some(picture) => {
                    ui::Image::from_texture(picture)
                        .corner_radius(AVATAR / 2.0)
                        .paint_at(ui, rect);
                }
                None => {
                    ui.painter().circle_filled(
                        rect.center(),
                        AVATAR / 2.0,
                        look.color(look.palette.control_bg_pressed),
                    );
                    widgets::icon(ui, rect.shrink(24.0), "user", look.quiet());
                }
            }
        });
    }

    fn mine(&mut self, ui: &mut Ui, look: &Look) {
        let (me, user_name, account) = {
            let state = self.state.get();
            (state.me.clone(), state.user_name.clone(), state.account)
        };
        let saved = self.saved.clone();
        let name = &mut self.name;
        let mut apply = false;
        kit::group(ui, look, tr("Your account"), "", |rows| {
            rows.row("user", tr("Full name"), "", |ui| {
                let changed = saved.as_ref().is_some_and(|s| name.trim() != s);
                ui.add_enabled_ui(changed, |ui| {
                    apply = kit::button(ui, look, tr("Apply")).clicked();
                });
                ui.add_enabled_ui(saved.is_some(), |ui| {
                    kit::entry(ui, look, name, tr("Full name"), false);
                });
            });
            rows.row("users", tr("User name"), &user_name, |_| {});
            let kind = if saved.is_some() {
                tr(account_type(account))
            } else {
                ""
            };
            rows.row("shield", tr("Account type"), kind, |_| {});
        });
        if apply {
            rename(&self.state, me, self.name.trim().to_owned());
        }
    }

    fn password(&mut self, ui: &mut Ui, look: &Look) {
        let changing = self.state.get().changing;
        let (first, again) = (&mut self.password, &mut self.again);
        let mut change = false;
        kit::group(
            ui,
            look,
            tr("Password"),
            tr("Changing it asks for an administrator's password"),
            |rows| {
                rows.row("lock", tr("New password"), "", |ui| {
                    kit::entry(ui, look, first, tr("New password"), true);
                });
                rows.row("lock", tr("Repeat the password"), "", |ui| {
                    kit::entry(ui, look, again, tr("Repeat the password"), true);
                });
                rows.row("", "", "", |ui| {
                    ui.add_enabled_ui(!changing, |ui| {
                        change = kit::primary(ui, look, tr("Change password")).clicked();
                    });
                });
            },
        );
        if !change {
            return;
        }
        if let Err(problem) = users::check_password(&self.password, &self.again) {
            self.state.bg.toast(tr(problem_text(problem)));
            return;
        }
        let path = self.state.get().me.clone();
        if path.is_empty() {
            self.state
                .bg
                .toast(tr("The accounts service is not available"));
            return;
        }
        change_password(&self.state, path, self.password.clone());
    }

    fn others(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look = cx.look;
        let (others, switching) = {
            let state = self.state.get();
            (state.others.clone(), state.switching)
        };
        let mut switch = None;
        let mut asked = None;
        kit::group(ui, look, tr("Other accounts"), "", |rows| {
            let Some(others) = &others else {
                return;
            };
            if others.is_empty() {
                rows.row("users", tr("There are no other accounts"), "", |_| {});
            }
            for other in others {
                let title = if other.real.is_empty() {
                    &other.user_name
                } else {
                    &other.real
                };
                let subtitle = format!("{} · {}", other.user_name, tr(other.kind.title()));
                rows.row("user", title, &subtitle, |ui| {
                    let bin = format!("{}: {title}", tr("Remove account"));
                    if kit::icon_button(ui, look, "delete", &bin).clicked() {
                        asked = Some(other.clone());
                    }
                    ui.add_enabled_ui(!switching, |ui| {
                        let label = tr(match other.kind.other() {
                            AccountKind::Administrator => "Make administrator",
                            AccountKind::Standard => "Make standard",
                        });
                        if kit::button(ui, look, label).clicked() {
                            switch = Some((other.path.clone(), other.kind.other()));
                        }
                    });
                });
            }
        });
        if let Some((path, kind)) = switch {
            set_type(&self.state, path, kind);
        }
        if let Some(other) = asked {
            self.removing = Some((other, cx.sheet_id()));
        }
    }

    /// Asks whether the files of a removed account are kept.
    fn question(&mut self, ui: &Ui, look: &Look) {
        let Some((other, id)) = &self.removing else {
            return;
        };
        let title = if other.real.is_empty() {
            &other.user_name
        } else {
            &other.real
        };
        let mut pressed = forms::Pressed::default();
        let left = sheet(ui.ctx(), look, *id, 440.0, |ui| {
            heading(
                ui,
                look,
                &format!("{} {title}?", tr("Remove the account of")),
            );
            ui.add(
                ui::Label::new(
                    ui::RichText::new(tr(
                        "The person will no longer be able to sign in. You can keep their files or delete them too.",
                    ))
                    .color(look.quiet()),
                )
                .wrap(),
            );
            pressed = forms::foot(
                ui,
                look,
                forms::Buttons {
                    accept: tr("Keep files"),
                    cancel: tr("Cancel"),
                    delete: Some(tr("Delete files")),
                },
                true,
            );
        });
        let uid = other.uid;
        if pressed.accept || pressed.delete {
            remove(&self.state, uid, pressed.delete);
            self.removing = None;
        } else if pressed.cancel || left {
            self.removing = None;
        }
    }

    fn add_account(&mut self, ui: &mut Ui, look: &Look) {
        let adding = self.state.get().adding;
        let new = &mut self.new;
        let mut create = false;
        kit::group(ui, look, tr("Add an account"), "", |rows| {
            rows.row("user", tr("Full name"), "", |ui| {
                let field = kit::entry(ui, look, &mut new.full, tr("Full name"), false);
                if field.changed() && !new.own_name {
                    new.user = users::suggest_user_name(&new.full);
                }
            });
            rows.row("users", tr("User name"), "", |ui| {
                let field = kit::entry(ui, look, &mut new.user, tr("User name"), false);
                if field.changed() {
                    new.own_name = !new.user.is_empty();
                }
            });
            rows.row("lock", tr("Password"), "", |ui| {
                kit::entry(ui, look, &mut new.password, tr("Password"), true);
            });
            rows.row("lock", tr("Repeat the password"), "", |ui| {
                kit::entry(ui, look, &mut new.again, tr("Repeat the password"), true);
            });
            if let Some(on) = kit::switch_row(
                rows,
                "shield",
                tr("Administrator"),
                tr("Can install software and change the settings of the computer"),
                new.admin,
                true,
            ) {
                new.admin = on;
            }
            rows.row("", "", "", |ui| {
                ui.add_enabled_ui(!adding, |ui| {
                    create = kit::primary(ui, look, tr("Add account")).clicked();
                });
            });
        });
        if !create {
            return;
        }
        let new = &self.new;
        let checked = users::check_new(&new.user, new.full.trim(), &new.password, &new.again);
        if let Err(problem) = checked {
            self.state.bg.toast(tr(problem_text(problem)));
            return;
        }
        let kind = if new.admin {
            AccountKind::Administrator
        } else {
            AccountKind::Standard
        };
        add(&self.state, new, kind);
    }
}

impl Page for Users {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look = cx.look;
        self.sync(ui);
        self.avatar(ui, look);
        self.mine(ui, look);
        self.password(ui, look);
        self.others(ui, cx);
        self.add_account(ui, look);
        self.question(ui, look);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_remote_error_loses_its_prefix() {
        assert_eq!(
            plain("GDBus.Error:org.freedesktop.Accounts.Error.PermissionDenied: Not authorized"),
            "Not authorized"
        );
        assert_eq!(plain("plain text"), "plain text");
    }

    #[test]
    fn the_account_type_is_named_from_the_number() {
        assert_eq!(account_type(1), "Administrator");
        assert_eq!(account_type(0), "Standard");
        assert_eq!(account_type(7), "Standard");
    }
}
