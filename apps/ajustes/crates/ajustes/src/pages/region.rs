//! Region and language: the language of the interface (kept by AccountsService for this user,
//! so it applies the next time they sign in) and the formats for dates, numbers and currency
//! (`org.gnome.system.locale`).

use ajustes_core::locales::{self, Locale};
use gio::prelude::*;
use glib::variant::ToVariant;
use nodalix_nui::ui::Ui;

use crate::app::{Cx, Page};
use crate::bg::{Bg, Live};
use crate::i18n::tr;
use crate::{bus, gs, kit};

const ACCOUNTS: &str = "org.freedesktop.Accounts";
const ACCOUNTS_PATH: &str = "/org/freedesktop/Accounts";
const USER: &str = "org.freedesktop.Accounts.User";

/// The installed locales, from `locale -a`.
async fn installed() -> Vec<Locale> {
    let Ok(process) = gio::Subprocess::newv(
        &[std::ffi::OsStr::new("locale"), std::ffi::OsStr::new("-a")],
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE,
    ) else {
        return Vec::new();
    };
    match process.communicate_utf8_future(None).await {
        Ok((Some(out), _)) => locales::parse(&out),
        _ => Vec::new(),
    }
}

/// The path of this user in AccountsService.
async fn user_path(connection: &gio::DBusConnection) -> Option<String> {
    let name = glib::user_name();
    let reply = bus::call(
        connection,
        ACCOUNTS,
        ACCOUNTS_PATH,
        ACCOUNTS,
        "FindUserByName",
        Some(&(name.to_str()?,).to_variant()),
    )
    .await
    .ok()?;
    reply
        .get::<(glib::variant::ObjectPath,)>()
        .map(|(p,)| p.to_string())
}

fn session_language() -> String {
    std::env::var("LANG").unwrap_or_default()
}

#[derive(Default)]
struct State {
    /// The installed languages; `None` until `locale -a` answered.
    locales: Option<Vec<Locale>>,
    /// The language in use.
    language: String,
    /// The account's path in AccountsService; empty without the service.
    user: String,
}

async fn load(live: &Live<State>) {
    let found = installed().await;
    // The language comes from AccountsService; without it, the session's own.
    let mut current = session_language();
    let mut user = String::new();
    if let Some(connection) = bus::system().await {
        if let Some(path) = user_path(&connection).await {
            if let Some(all) = bus::properties(&connection, ACCOUNTS, &path, USER).await {
                if let Some(lang) = all.get("Language").and_then(|v| v.str()) {
                    if !lang.is_empty() {
                        current = lang.to_owned();
                    }
                }
            }
            user = path;
        }
    }
    live.set(|s| {
        s.language = locales::normalize(&current).unwrap_or(current);
        s.locales = Some(found);
        s.user = user;
    });
}

fn set_language(live: &Live<State>, path: String, code: String) {
    live.run(move |live| async move {
        let Some(connection) = bus::system().await else {
            return;
        };
        match bus::call(
            &connection,
            ACCOUNTS,
            &path,
            USER,
            "SetLanguage",
            Some(&(code.as_str(),).to_variant()),
        )
        .await
        {
            Ok(_) => live.set(|s| s.language = code),
            Err(error) => live.bg.toast(error.message().to_string()),
        }
    });
}

pub struct Region {
    state: Live<State>,
    formats: Option<gs::Gs>,
}

impl Region {
    pub fn new(bg: &Bg) -> Self {
        let state = Live::new(bg, State::default());
        state.run(|live| async move { load(&live).await });
        Self {
            state,
            formats: gs::open("org.gnome.system.locale"),
        }
    }
}

impl Page for Region {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look = cx.look;
        let (found, language, user) = {
            let state = self.state.get();
            (
                state.locales.clone(),
                state.language.clone(),
                state.user.clone(),
            )
        };
        let found = found.unwrap_or_default();
        let labels: Vec<&str> = found.iter().map(|l| l.label.as_str()).collect();
        let mut chosen = None;
        kit::group(ui, look, "", "", |rows| {
            rows.row(
                "globe",
                tr("Language"),
                tr("Applies the next time you sign in"),
                |ui| {
                    ui.add_enabled_ui(!found.is_empty() && !user.is_empty(), |ui| {
                        chosen = kit::pick(
                            ui,
                            look,
                            "language",
                            tr("Language"),
                            &labels,
                            found.iter().position(|l| l.code == language),
                            260.0,
                        );
                    });
                },
            );
        });
        if let Some(locale) = chosen.and_then(|at| found.get(at)) {
            set_language(&self.state, user, locale.code.clone());
        }
        let Some(formats) = &self.formats else {
            return;
        };
        let settings = formats.settings();
        let region = settings.string("region");
        let mut with_default = vec![tr("Same as the language")];
        with_default.extend(labels.iter().copied());
        let selected = found
            .iter()
            .position(|l| l.code == region.as_str())
            .map_or(0, |p| p + 1);
        let mut chosen = None;
        kit::group(ui, look, "", "", |rows| {
            rows.row(
                "calendar",
                tr("Formats"),
                tr("Dates, numbers and currency"),
                |ui| {
                    let enabled = !found.is_empty() && settings.is_writable("region");
                    ui.add_enabled_ui(enabled, |ui| {
                        chosen = kit::pick(
                            ui,
                            look,
                            "formats",
                            tr("Formats"),
                            &with_default,
                            (!found.is_empty()).then_some(selected),
                            260.0,
                        );
                    });
                },
            );
        });
        let Some(chosen) = chosen else {
            return;
        };
        let region = if chosen == 0 {
            String::new()
        } else {
            match found.get(chosen - 1) {
                Some(l) => l.code.clone(),
                None => return,
            }
        };
        // A refused write (a locked key) is not reported: the row shows the stored value
        // again.
        let _ = settings.set_string("region", &region);
    }
}
