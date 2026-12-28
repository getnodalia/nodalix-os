//! Cloud storage: Google Drive, OneDrive, Dropbox and iCloud Drive, set up with `rclone` and
//! mounted under `~/Nube` so every program, the file manager first, sees them as folders. The
//! list of accounts is a file the file manager reads; a mount is a user service per account.

use std::path::PathBuf;
use std::time::Duration;

use ajustes_core::cloud::{self, Account, Provider, Step};
use nodalix_nui::theme::Look;
use nodalix_nui::ui::Ui;

use crate::app::{Cx, Page};
use crate::bg::{Bg, Every, Live};
use crate::cmd::{capture, run};
use crate::i18n::tr;
use crate::kit;

const POLL_SECONDS: f64 = 5.0;

fn home() -> String {
    glib::home_dir().to_string_lossy().into_owned()
}

fn list_file() -> PathBuf {
    glib::user_config_dir().join("nodalix").join("cloud.json")
}

fn read_accounts() -> Vec<Account> {
    std::fs::read_to_string(list_file())
        .map(|text| cloud::parse(&text))
        .unwrap_or_default()
}

/// Writes the list whole into a temporary file and renames it, so the file manager never reads
/// half of it.
fn write_accounts(accounts: &[Account]) -> std::io::Result<()> {
    let file = list_file();
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let temporary = file.with_extension("json.tmp");
    std::fs::write(&temporary, cloud::to_json(accounts))?;
    std::fs::rename(temporary, file)
}

fn env_file(id: &str) -> PathBuf {
    glib::user_config_dir()
        .join("nodalix")
        .join("cloud")
        .join(format!("{id}.env"))
}

/// Puts in place what an account's mount needs: the instance's folder and, once, the unit every
/// instance is made from. Returns whether the unit changed, so systemd must read it again.
fn install(account: &Account) -> std::io::Result<bool> {
    let env = env_file(&account.id);
    if let Some(folder) = env.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut vars = cloud::instance_env(&account.mount_dir(&home()));
    if account.provider == Provider::Nodalia {
        let config = env.with_extension("conf");
        vars.push_str(&format!("RCLONE_CONFIG={}\n", config.display()));
    }
    std::fs::write(env, vars)?;
    let unit = glib::user_config_dir()
        .join("systemd")
        .join("user")
        .join("nodalix-cloud@.service");
    if std::fs::read_to_string(&unit).is_ok_and(|text| text == cloud::UNIT_TEMPLATE) {
        return Ok(false);
    }
    if let Some(folder) = unit.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(unit, cloud::UNIT_TEMPLATE)?;
    Ok(true)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    Mounted,
    Mounting,
    Failed,
    Stopped,
}

async fn status(account: &Account) -> Status {
    let output = capture(&["systemctl", "--user", "is-active", &account.unit()], None).await;
    match output.out.trim() {
        "active" => Status::Mounted,
        "activating" | "reloading" => Status::Mounting,
        "failed" => Status::Failed,
        _ => Status::Stopped,
    }
}

fn status_text(status: Status) -> &'static str {
    match status {
        Status::Mounted => "Connected",
        Status::Mounting => "Connecting…",
        Status::Failed => "Could not connect",
        Status::Stopped => "Not connected",
    }
}

fn provider_icon(provider: Provider) -> &'static str {
    match provider {
        Provider::ICloudDrive | Provider::Nodalia => "cloud",
        _ => "folder",
    }
}

/// The first line a failed command said, the part worth showing in a notice.
fn first_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or_default()
        .chars()
        .take(160)
        .collect()
}

/// What is going on while an account is added.
#[derive(Clone, Default)]
struct Adding {
    /// What is being done, or why it could not be.
    note: String,
    busy: bool,
    /// The verification code is being waited for.
    wants_code: bool,
}

#[derive(Default)]
struct State {
    /// `None` until it is known.
    rclone: Option<bool>,
    /// `None` until the list was read.
    accounts: Option<Vec<(Account, Status)>>,
    /// The account being connected, disconnected or removed.
    changing: Option<String>,
    adding: Adding,
    /// The answer to a question for the person: `Some(None)` is a cancel.
    answer: Option<Option<String>>,
    cancelled: bool,
    /// Accounts added so far, so the form is emptied after each.
    added: u64,
}

async fn reload(live: &Live<State>) {
    // Looked for until it is found, so a page that polls does not start `rclone` each time.
    if live.get().rclone != Some(true) {
        let found = run(&["rclone", "version"]).await.is_some();
        live.set(|s| s.rclone = Some(found));
    }
    let mut shown = Vec::new();
    for account in read_accounts() {
        let state = status(&account).await;
        shown.push((account, state));
    }
    live.set(|s| s.accounts = Some(shown));
}

/// Connects or disconnects. A connected account is also set to connect when the person signs in,
/// which is what `enable` does.
async fn set_mounted(live: &Live<State>, account: &Account, on: bool) {
    match install(account) {
        Ok(true) => {
            capture(&["systemctl", "--user", "daemon-reload"], None).await;
        }
        Ok(false) => {}
        Err(_) => {
            live.bg.toast(tr("Could not prepare the connection"));
            return;
        }
    }
    let verb = if on { "enable" } else { "disable" };
    let output = capture(
        &["systemctl", "--user", verb, "--now", &account.unit()],
        None,
    )
    .await;
    if !output.ok {
        let detail = first_line(&output.err);
        live.bg.toast(if detail.is_empty() {
            tr("Could not change the connection").to_owned()
        } else {
            format!("{}: {detail}", tr("Could not change the connection"))
        });
    }
}

async fn remove(live: &Live<State>, account: &Account) {
    capture(
        &["systemctl", "--user", "disable", "--now", &account.unit()],
        None,
    )
    .await;
    if account.provider == Provider::Nodalia {
        let _ = std::fs::remove_file(env_file(&account.id).with_extension("conf"));
    } else {
        capture(&["rclone", "config", "delete", &account.remote()], None).await;
    }
    let id = account.id.clone();
    let saved = gio::spawn_blocking(move || {
        let _ = std::fs::remove_file(env_file(&id));
        let rest: Vec<Account> = read_accounts().into_iter().filter(|a| a.id != id).collect();
        write_accounts(&rest).is_ok()
    })
    .await
    .unwrap_or(false);
    if !saved {
        live.bg.toast(tr("Could not save the list"));
    }
}

/// What the person typed in the form.
struct Request {
    provider: Provider,
    name: String,
    server: String,
    apple_id: String,
    password: String,
}

fn say(live: &Live<State>, text: &str) {
    live.set(|s| s.adding.note = text.to_owned());
}

/// Waits for the person to give the code, or to cancel.
async fn ask_code(live: &Live<State>) -> Option<String> {
    live.set(|s| {
        s.answer = None;
        s.adding.wants_code = true;
        s.adding.note =
            tr("Allow access on your Apple device and enter the six-digit code it shows")
                .to_owned();
    });
    loop {
        let answer = live.get().answer.take();
        if let Some(answer) = answer {
            live.set(|s| s.adding.wants_code = false);
            return answer;
        }
        glib::timeout_future(Duration::from_millis(200)).await;
    }
}

/// The browser sign-in: `rclone authorize` opens the provider's page and prints a token once the
/// person has agreed.
async fn authorize(live: &Live<State>, provider: Provider) -> Result<String, String> {
    let process = gio::Subprocess::newv(
        &[
            std::ffi::OsStr::new("rclone"),
            std::ffi::OsStr::new("authorize"),
            std::ffi::OsStr::new(provider.key()),
        ],
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE,
    )
    .map_err(|_| tr("rclone is not installed").to_owned())?;
    // Cancel ends the sign-in.
    let watch = glib::timeout_add_local(Duration::from_millis(200), {
        let (live, process) = (live.clone(), process.clone());
        move || {
            if live.get().cancelled {
                process.force_exit();
            }
            glib::ControlFlow::Continue
        }
    });
    let output = process.communicate_utf8_future(None::<String>).await;
    watch.remove();
    if live.get().cancelled {
        return Err(tr("Cancelled").to_owned());
    }
    let text = output
        .ok()
        .and_then(|(out, _)| out)
        .map(|s| s.to_string())
        .unwrap_or_default();
    cloud::extract_token(&text).ok_or_else(|| tr("The sign-in did not finish").to_owned())
}

/// The whole of adding: sign in, make the `rclone` remote, record the account.
async fn add(live: &Live<State>, request: Request) -> Result<(), String> {
    let Request {
        provider,
        name,
        server,
        apple_id,
        password,
    } = request;
    if provider == Provider::ICloudDrive && (apple_id.is_empty() || password.is_empty()) {
        return Err(tr("Enter your Apple ID and password").to_owned());
    }
    say(live, tr("Checking rclone…"));
    if run(&["rclone", "version"]).await.is_none() {
        return Err(tr("rclone is not installed").to_owned());
    }
    let taken: Vec<String> = read_accounts().into_iter().map(|a| a.id).collect();
    let account = Account {
        id: cloud::new_id(provider, &name, &taken),
        provider,
        name,
    };
    if provider == Provider::Nodalia {
        return add_nodalia(&account, &server, &apple_id, &password).await;
    }
    let remote = account.remote();

    let mut create: Vec<String> = ["rclone", "config", "create", &remote, provider.key()]
        .map(str::to_owned)
        .to_vec();
    if provider.uses_browser() {
        say(live, tr("Sign in in the browser window that opens…"));
        let token = authorize(live, provider).await?;
        create.extend(["token".to_owned(), token]);
    } else {
        // The password goes in obscured, as `rclone` stores it, and never on a command line
        // as it was typed.
        let obscured = capture(&["rclone", "obscure", "-"], Some(&password)).await;
        if !obscured.ok {
            return Err(tr("The password could not be prepared").to_owned());
        }
        create.extend([
            "apple_id".to_owned(),
            apple_id,
            "password".to_owned(),
            obscured.out.trim().to_owned(),
        ]);
    }
    create.push("--non-interactive".to_owned());

    say(live, tr("Setting up the connection…"));
    if let Err(message) = configure(live, &remote, &create).await {
        capture(&["rclone", "config", "delete", &remote], None).await;
        return Err(message);
    }
    let finish = || -> std::io::Result<()> {
        install(&account)?;
        let mut accounts = read_accounts();
        accounts.push(account.clone());
        write_accounts(&accounts)
    };
    if finish().is_err() {
        capture(&["rclone", "config", "delete", &remote], None).await;
        return Err(tr("Could not save the list").to_owned());
    }
    capture(&["systemctl", "--user", "daemon-reload"], None).await;
    Ok(())
}

/// Runs `rclone config create` and answers what it asks: with its own default, except for a
/// verification code, which only the person has.
async fn configure(live: &Live<State>, remote: &str, create: &[String]) -> Result<(), String> {
    let args: Vec<&str> = create.iter().map(String::as_str).collect();
    let mut output = capture(&args, None).await;
    for _ in 0..12 {
        if !output.ok {
            let detail = first_line(&output.err);
            return Err(if detail.is_empty() {
                tr("The connection could not be set up").to_owned()
            } else {
                detail
            });
        }
        match cloud::parse_step(&output.out) {
            Step::Done => return Ok(()),
            Step::Failed(error) => return Err(first_line(&error)),
            Step::Ask {
                state,
                name,
                default,
                ..
            } => {
                let answer = if cloud::asks_for_code(&name) {
                    // Ask again until it looks like a code, or the person gives up.
                    loop {
                        match ask_code(live).await {
                            Some(code) if cloud::is_valid_code(&code) => {
                                break code.trim().to_owned()
                            }
                            Some(_) => say(live, tr("The code has six digits")),
                            None => return Err(tr("Cancelled").to_owned()),
                        }
                    }
                } else {
                    default
                };
                output = capture(
                    &[
                        "rclone",
                        "config",
                        "update",
                        remote,
                        "--continue",
                        "--state",
                        &state,
                        "--result",
                        &answer,
                        "--non-interactive",
                    ],
                    None,
                )
                .await;
            }
        }
    }
    Err(tr("The connection could not be set up").to_owned())
}

fn start_adding(live: &Live<State>, request: Request) {
    live.set(|s| {
        s.cancelled = false;
        s.adding = Adding {
            note: String::new(),
            busy: true,
            wants_code: false,
        };
    });
    live.run(move |live| async move {
        let result = add(&live, request).await;
        let added = result.is_ok();
        live.set(|s| {
            s.adding = Adding {
                note: result.err().unwrap_or_default(),
                busy: false,
                wants_code: false,
            };
            if added {
                s.added += 1;
            }
        });
        if added {
            live.bg.toast(tr("Cloud storage added"));
        }
        reload(&live).await;
    });
}

fn change(live: &Live<State>, account: Account, on: Option<bool>) {
    live.set(|s| s.changing = Some(account.id.clone()));
    live.run(move |live| async move {
        match on {
            Some(on) => set_mounted(&live, &account, on).await,
            None => remove(&live, &account).await,
        }
        reload(&live).await;
        live.set(|s| s.changing = None);
    });
}

pub struct Cloud {
    state: Live<State>,
    every: Every,
    provider: usize,
    name: String,
    server: String,
    apple_id: String,
    password: String,
    code: String,
    /// The value of `added` the form was last emptied for.
    seen: u64,
}

impl Cloud {
    pub fn new(bg: &Bg) -> Self {
        Self {
            state: Live::new(bg, State::default()),
            every: Every::default(),
            provider: 0,
            name: String::new(),
            server: String::new(),
            apple_id: String::new(),
            password: String::new(),
            code: String::new(),
            seen: 0,
        }
    }

    fn accounts(&self, ui: &mut Ui, cx: &mut Cx<'_>, accounts: &[(Account, Status)], busy: bool) {
        let look_of = cx.look;
        let mut forget = None;
        kit::group(ui, look_of, tr("Your storage"), "", |rows| {
            if accounts.is_empty() {
                rows.row(
                    "folder",
                    tr("No cloud storage yet"),
                    tr("Add one below and it shows up in the file manager"),
                    |_| {},
                );
            }
            for (account, state) in accounts {
                let title = if account.name.trim().is_empty() {
                    account.provider.title()
                } else {
                    &account.name
                };
                let detail = format!("{} · {}", account.provider.title(), tr(status_text(*state)));
                let on = matches!(state, Status::Mounted | Status::Mounting);
                rows.row(provider_icon(account.provider), title, &detail, |ui| {
                    ui.add_enabled_ui(!busy, |ui| {
                        let bin = format!("{}: {title}", tr("Remove"));
                        if kit::icon_button(ui, look_of, "delete", &bin).clicked() {
                            forget = Some(account.clone());
                        }
                        let words = tr(if on { "Disconnect" } else { "Connect" });
                        if kit::button(ui, look_of, words).clicked() {
                            change(&self.state, account.clone(), Some(!on));
                        }
                    });
                });
            }
        });
        if let Some(account) = forget {
            let live = self.state.clone();
            cx.confirm(
                tr("Remove this storage?"),
                tr("It is disconnected and forgotten here. Your files in the cloud stay where they are."),
                tr("Remove"),
                move || change(&live, account, None),
            );
        }
    }

    fn form(&mut self, ui: &mut Ui, look_of: &Look, adding: &Adding) {
        let titles: Vec<&str> = Provider::ALL.iter().map(|p| p.title()).collect();
        let provider = Provider::ALL
            .get(self.provider)
            .copied()
            .unwrap_or(Provider::Drive);
        let free = !adding.busy;
        kit::group(ui, look_of, tr("Add storage"), "", |rows| {
            rows.row("cloud", tr("Service"), "", |ui| {
                ui.add_enabled_ui(free, |ui| {
                    if let Some(at) = kit::pick(
                        ui,
                        look_of,
                        "cloud-service",
                        tr("Service"),
                        &titles,
                        Some(self.provider),
                        220.0,
                    ) {
                        if self.provider != at {
                            self.apple_id.clear();
                            self.password.clear();
                            self.server.clear();
                            if Provider::ALL.get(at) == Some(&Provider::Nodalia) {
                                self.server = "https://cuenta.getnodalia.com/dav/".into();
                            }
                            self.provider = at;
                        }
                    }
                });
            });
            rows.row("pen", tr("Name"), "", |ui| {
                ui.add_enabled_ui(free, |ui| {
                    kit::entry(ui, look_of, &mut self.name, tr("Name"), false);
                });
            });
            if !provider.uses_browser() {
                if provider == Provider::Nodalia {
                    rows.row("cloud", "WebDAV", "https://…/dav/", |ui| {
                        ui.add_enabled_ui(free, |ui| {
                            kit::entry(ui, look_of, &mut self.server, "https://…/dav/", false);
                        });
                    });
                    if let Some(base) = cloud::nodalia_origin(&self.server) {
                        rows.row("", "Nodalia", "", |ui| {
                            for (label, suffix) in [
                                (tr("Sign in"), ""),
                                (tr("Create account"), "#crear"),
                            ] {
                                if kit::button(ui, look_of, label).clicked() {
                                    let url = format!("{base}/cuenta/{suffix}");
                                    glib::MainContext::default().spawn_local(async move {
                                        run(&["gio", "open", &url]).await;
                                    });
                                }
                            }
                        });
                    }
                }
                let login = if provider == Provider::Nodalia {
                    tr("User name")
                } else {
                    tr("Apple ID")
                };
                rows.row("user", login, "", |ui| {
                    ui.add_enabled_ui(free, |ui| {
                        kit::entry(ui, look_of, &mut self.apple_id, login, false);
                    });
                });
                let secret = if provider == Provider::Nodalia {
                    tr("Device key")
                } else {
                    tr("Password")
                };
                rows.row("lock", secret, "", |ui| {
                    ui.add_enabled_ui(free, |ui| {
                        kit::entry(ui, look_of, &mut self.password, secret, true);
                    });
                });
            }
            if adding.wants_code {
                rows.row("shield", tr("Verification code"), "", |ui| {
                    kit::entry(ui, look_of, &mut self.code, tr("Verification code"), false);
                });
            }
        });
        let note = if adding.note.is_empty() {
            tr("It is mounted in the Nube folder of your home and shows up in the file manager")
                .to_owned()
        } else {
            adding.note.clone()
        };
        let mut go = false;
        let mut cancel = false;
        kit::group(ui, look_of, "", "", |rows| {
            rows.row("", &note, "", |ui| {
                // While a verification code is asked for, the button gives it.
                let words = if adding.wants_code {
                    tr("Continue")
                } else {
                    tr("Sign in and add")
                };
                ui.add_enabled_ui(free || adding.wants_code, |ui| {
                    go = kit::primary(ui, look_of, words).clicked();
                });
                if adding.busy {
                    cancel = kit::button(ui, look_of, tr("Cancel")).clicked();
                    kit::spinner(ui, look_of);
                }
            });
        });
        if cancel {
            self.state.set(|s| {
                s.cancelled = true;
                s.answer = Some(None);
            });
        } else if go && adding.wants_code {
            let code = std::mem::take(&mut self.code);
            self.state.set(|s| s.answer = Some(Some(code)));
        } else if go {
            start_adding(
                &self.state,
                Request {
                    provider,
                    name: self.name.trim().to_owned(),
                    server: self.server.trim().to_owned(),
                    apple_id: self.apple_id.trim().to_owned(),
                    password: self.password.clone(),
                },
            );
        }
    }
}

impl Page for Cloud {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look_of = cx.look;
        if self.every.due(ui.ctx(), POLL_SECONDS) {
            self.state
                .refresh(|live| async move { reload(&live).await });
        }
        let (rclone, accounts, changing, adding, added) = {
            let state = self.state.get();
            (
                state.rclone,
                state.accounts.clone(),
                state.changing.is_some(),
                state.adding.clone(),
                state.added,
            )
        };
        if added != self.seen {
            self.seen = added;
            self.name.clear();
            self.apple_id.clear();
            self.password.clear();
        }
        if !adding.wants_code {
            self.code.clear();
        }
        if rclone == Some(false) {
            kit::banner(
                ui,
                look_of,
                &format!(
                    "{}. {}",
                    tr("rclone is not installed"),
                    tr("Install the rclone package to use cloud storage")
                ),
            );
        }
        if let Some(accounts) = &accounts {
            self.accounts(ui, cx, accounts, changing);
        }
        self.form(ui, look_of, &adding);
    }
}

async fn add_nodalia(account: &Account, server: &str, user: &str, key: &str) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let failed = || tr("The connection could not be set up").to_owned();
    if key.is_empty()
        || read_accounts()
            .iter()
            .any(|a| cloud::folder_name(a) == cloud::folder_name(account))
    {
        return Err(failed());
    }
    let result = capture(&["rclone", "obscure", "-"], Some(key)).await;
    if !result.ok {
        return Err(failed());
    }
    let config =
        cloud::nodalia_config(account, server, user, result.out.trim()).ok_or_else(failed)?;
    let path = env_file(&account.id).with_extension("conf");
    std::fs::create_dir_all(path.parent().ok_or_else(failed)?).map_err(|_| failed())?;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .map_err(|_| failed())?;
    let written = file
        .write_all(config.as_bytes())
        .and_then(|_| file.sync_all())
        .is_ok();
    drop(file);
    let remote = format!("{}:", account.remote());
    let connected = written
        && capture(
            &[
                "rclone",
                "--config",
                &path.to_string_lossy(),
                "lsf",
                &remote,
                "--max-depth",
                "1",
                "--retries",
                "1",
                "--low-level-retries",
                "1",
            ],
            None,
        )
        .await
        .ok;
    let saved = connected
        && install(account)
            .and_then(|_| {
                let mut accounts = read_accounts();
                accounts.push(account.clone());
                write_accounts(&accounts)
            })
            .is_ok();
    if !saved {
        let _ = std::fs::remove_file(path);
        return Err(failed());
    }
    capture(&["systemctl", "--user", "daemon-reload"], None).await;
    Ok(())
}
