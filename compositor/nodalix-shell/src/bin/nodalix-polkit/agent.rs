// SPDX-License-Identifier: GPL-3.0-or-later
//! The session's answer to polkit: when a program needs permission, the window that asks for
//! it is opened, and polkit is told how it ended. The password never comes through here.

use std::{
    collections::HashMap,
    io::Write,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::Duration,
};

use zbus::zvariant::{OwnedValue, Value};

const PATH: &str = "/os/nodalix/PolkitAgent";

/// Who may give the permission: a kind, such as "unix-user", and what says which one.
type Identity = (String, HashMap<String, OwnedValue>);

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.PolicyKit1.Error")]
enum Refusal {
    #[zbus(error)]
    ZBus(zbus::Error),
    Cancelled(String),
    Failed(String),
}

/// The user to ask: the one at the desk if it may, else the first who may.
fn choose(identities: &[Identity], own: u32) -> Option<u32> {
    let users: Vec<u32> = identities
        .iter()
        .filter(|(kind, _)| kind == "unix-user")
        .filter_map(|(_, details)| u32::try_from(details.get("uid")?).ok())
        .collect();
    users
        .iter()
        .find(|user| **user == own)
        .or(users.first())
        .copied()
}

/// Who this program runs as, from what the kernel says of it.
fn own_user(status: &str) -> Option<u32> {
    status
        .lines()
        .find_map(|line| line.strip_prefix("Uid:"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

fn name_of(user: u32) -> Option<String> {
    let answer = Command::new("id")
        .args(["-nu", &user.to_string()])
        .output()
        .ok()?;
    let name = String::from_utf8(answer.stdout).ok()?;
    answer.status.success().then(|| name.trim().to_owned())
}

/// What the window is told: the message, whose password, and the request's secret number,
/// none of which may be seen by other programs.
pub fn request(message: &str, user: &str, cookie: &str) -> String {
    [message, user, cookie].join("\0")
}

/// The reverse of [`request`].
pub fn requested(text: &str) -> Option<(String, String, String)> {
    let mut parts = text.split('\0');
    let mut next = || parts.next().map(str::to_owned);
    Some((next()?, next()?, next()?))
}

struct Agent {
    /// The agent belongs to one login for its entire lifetime.
    own: u32,
    /// The windows open now, by the request each is for.
    open: Arc<Mutex<HashMap<String, Child>>>,
}

impl Agent {
    fn for_process(status: &str) -> zbus::Result<Self> {
        let own = own_user(status)
            .ok_or_else(|| zbus::Error::Failure("cannot identify the session user".into()))?;
        Ok(Self {
            own,
            open: Default::default(),
        })
    }

    /// Opens the window and keeps it under the request's number.
    fn ask(&self, message: &str, user: &str, cookie: &str) -> std::io::Result<()> {
        let mut window = Command::new(std::env::current_exe()?)
            .arg("--ask")
            .stdin(Stdio::piped())
            .spawn()?;
        if let Some(mut told) = window.stdin.take() {
            told.write_all(request(message, user, cookie).as_bytes())?;
        }
        if let Ok(mut open) = self.open.lock() {
            open.insert(cookie.to_owned(), window);
        }
        Ok(())
    }

    /// How the window for a request ended, once it has. One that was taken away counts as
    /// given up.
    fn ended(&self, cookie: &str) -> Option<bool> {
        let Ok(mut open) = self.open.lock() else {
            return Some(false);
        };
        let done = match open.get_mut(cookie)?.try_wait() {
            Ok(None) => return None,
            Ok(Some(status)) => status.success(),
            Err(_) => false,
        };
        open.remove(cookie);
        Some(done)
    }
}

#[zbus::interface(name = "org.freedesktop.PolicyKit1.AuthenticationAgent")]
impl Agent {
    #[allow(clippy::too_many_arguments)]
    async fn begin_authentication(
        &self,
        action_id: String,
        message: String,
        _icon_name: String,
        _details: HashMap<String, String>,
        cookie: String,
        identities: Vec<Identity>,
    ) -> Result<(), Refusal> {
        let user = choose(&identities, self.own)
            .and_then(name_of)
            .ok_or_else(|| Refusal::Failed("there is nobody to ask".into()))?;
        tracing::info!(action = %action_id, "permission asked for");
        self.ask(&message, &user, &cookie)
            .map_err(|error| Refusal::Failed(format!("the window did not open: {error}")))?;
        loop {
            match self.ended(&cookie) {
                Some(true) => return Ok(()),
                Some(false) => return Err(Refusal::Cancelled("not authorized".into())),
                None => async_io::Timer::after(Duration::from_millis(100)).await,
            };
        }
    }

    fn cancel_authentication(&self, cookie: String) {
        if let Ok(mut open) = self.open.lock()
            && let Some(window) = open.get_mut(&cookie)
            && let Err(error) = window.kill()
        {
            tracing::warn!(%error, "the window did not close");
        }
    }
}

/// Offers itself to polkit for this session and serves until the session ends.
pub fn serve() -> zbus::Result<()> {
    let Ok(session) = std::env::var("XDG_SESSION_ID") else {
        tracing::warn!("not in a session: nobody to answer for");
        return Ok(());
    };
    let locale = std::env::var("LANG").unwrap_or_else(|_| "C.UTF-8".to_owned());
    // Read the real UID before registering, outside the async request handler.
    let agent = Agent::for_process(&std::fs::read_to_string("/proc/self/status")?)?;
    let system = zbus::blocking::connection::Builder::system()?
        .serve_at(PATH, agent)?
        .build()?;
    let subject = (
        "unix-session",
        HashMap::from([("session-id", Value::from(session))]),
    );
    system.call_method(
        Some("org.freedesktop.PolicyKit1"),
        "/org/freedesktop/PolicyKit1/Authority",
        Some("org.freedesktop.PolicyKit1.Authority"),
        "RegisterAuthenticationAgent",
        &(subject, locale, PATH),
    )?;
    tracing::info!("answering polkit");
    loop {
        std::thread::park();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(uid: u32) -> Identity {
        let uid = Value::from(uid).try_to_owned().expect("a value");
        ("unix-user".into(), HashMap::from([("uid".into(), uid)]))
    }

    #[test]
    fn the_one_at_the_desk_is_asked_if_it_may_give_it() {
        let group = ("unix-group".to_owned(), HashMap::new());
        let who = [group, user(0), user(1000)];
        assert_eq!(choose(&who, 1000), Some(1000));
        assert_eq!(choose(&who, 1001), Some(0));
        assert_eq!(choose(&[], 1000), None);
        assert_eq!(
            own_user("Name:\tx\nUid:\t1000\t1000\t1000\t1000\n"),
            Some(1000)
        );
    }

    #[test]
    fn registration_requires_a_real_uid_and_each_request_still_chooses_from_its_list() {
        assert!(Agent::for_process("Name:\tpolkit\n").is_err());
        assert!(Agent::for_process("Uid:\tinvalid\t0").is_err());
        let agent = Agent::for_process("Uid:\t1000\t0\t0\t0").unwrap();
        assert_eq!(agent.own, 1000);
        assert_eq!(choose(&[user(0), user(1000)], agent.own), Some(1000));
        assert_eq!(choose(&[user(1200)], agent.own), Some(1200));
        assert_eq!(choose(&[], agent.own), None);
    }

    #[test]
    fn the_window_is_told_what_it_asks_for() {
        let told = request("Instalar\nalgo", "daniel", "1-abc");
        assert_eq!(
            requested(&told),
            Some(("Instalar\nalgo".into(), "daniel".into(), "1-abc".into()))
        );
        assert_eq!(requested("solo"), None);
    }
}
