// SPDX-License-Identifier: GPL-3.0-or-later
//! One conversation with the lab seat's greetd daemon. No shell expansion,
//! password verification, disk history or user-supplied launch commands.
use serde::Serialize;
use serde_json::Value;
use std::{
    io::{self, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    time::Duration,
};
use zeroize::Zeroizing;

const LIMIT: usize = 64 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Desktop {
    Native,
    Recovery,
}
impl Desktop {
    pub fn label(self) -> &'static str {
        match self {
            Self::Native => "Nodalix Wayland",
            Self::Recovery => "Recuperación",
        }
    }
    pub fn other(self) -> Self {
        match self {
            Self::Native => Self::Recovery,
            Self::Recovery => Self::Native,
        }
    }
    fn launch(self) -> Request<'static> {
        match self {
            Self::Native => Request::StartSession {
                cmd: &["/usr/lib/nodalix/shell/nodalix-compositor", "--session"],
                env: &[
                    "XDG_SESSION_TYPE=wayland",
                    "XDG_CURRENT_DESKTOP=Nodalix",
                    // Profiles are deliberately disabled. Launchers and
                    // keyboard shortcuts still need a system search path.
                    "PATH=/usr/local/sbin:/usr/local/bin:/usr/bin",
                    "XDG_SESSION_DESKTOP=nodalix-native",
                    "DESKTOP_SESSION=nodalix-native",
                ],
            },
            Self::Recovery => Request::StartSession {
                cmd: &["/usr/lib/nodalix/nodalix-gnome-session"],
                env: &[
                    "XDG_SESSION_TYPE=wayland",
                    "XDG_CURRENT_DESKTOP=GNOME",
                    "XDG_SESSION_DESKTOP=gnome",
                    "DESKTOP_SESSION=nodalix",
                ],
            },
        }
    }
}

pub enum Action {
    Connect,
    Begin(String, Desktop),
    Answer(Zeroizing<String>),
    Cancel,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Reply {
    Prompt { text: String, hidden: bool },
    Reset(bool),
    Started,
    Unavailable,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Request<'a> {
    CreateSession {
        username: &'a str,
    },
    PostAuthMessageResponse {
        response: Option<&'a str>,
    },
    StartSession {
        cmd: &'a [&'a str],
        env: &'a [&'a str],
    },
    CancelSession,
}

fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

fn exchange(io: &mut (impl Read + Write), request: Request<'_>) -> io::Result<Value> {
    // Capacity includes worst-case JSON escaping of the bounded input.
    let mut payload = Zeroizing::new(Vec::with_capacity(4096));
    serde_json::to_writer(&mut *payload, &request)?;
    io.write_all(&(payload.len() as u32).to_ne_bytes())?;
    io.write_all(&payload)?;
    io.flush()?;
    drop(payload);
    let mut length = [0; 4];
    io.read_exact(&mut length)?;
    let len = u32::from_ne_bytes(length) as usize;
    if !(1..=LIMIT).contains(&len) {
        return Err(invalid());
    }
    let mut bytes = vec![0; len];
    io.read_exact(&mut bytes)?;
    serde_json::from_slice(&bytes).map_err(|_| invalid())
}

pub fn account(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('-')
        && !matches!(name, "root" | "greeter" | "nodalix-greeter")
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

fn dedicated(passwd: &str, uid: u32) -> bool {
    uid != 0
        && passwd.lines().any(|line| {
            let mut fields = line.split(':');
            matches!(fields.next(), Some("greeter" | "nodalix-greeter"))
                && fields.nth(1).and_then(|v| v.parse().ok()) == Some(uid)
        })
}

pub fn check_identity() -> io::Result<()> {
    let uid = rustix::process::geteuid();
    if uid != rustix::process::getuid()
        || !dedicated(&std::fs::read_to_string("/etc/passwd")?, uid.as_raw())
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

pub fn connect() -> io::Result<UnixStream> {
    check_identity()?;
    let path = PathBuf::from(std::env::var_os("GREETD_SOCK").ok_or_else(invalid)?);
    if !path.is_absolute() {
        return Err(invalid());
    }
    let stream = UnixStream::connect(path)?;
    if !rustix::net::sockopt::socket_peercred(&stream)?
        .uid
        .is_root()
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    stream.set_read_timeout(Some(Duration::from_secs(60)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    Ok(stream)
}

pub struct Broker<T> {
    io: T,
    pending: Option<Desktop>,
}

impl<T: Read + Write> Broker<T> {
    pub fn new(io: T) -> Self {
        Self { io, pending: None }
    }

    fn reset(&mut self, failed: bool) -> io::Result<Reply> {
        self.pending = None;
        let mut reply = exchange(&mut self.io, Request::CancelSession)?;
        // greetd 0.10 removes the pending session before notifying its PAM
        // worker. A worker that already exited on refusal can no longer
        // receive that notification. Confirm the empty state once, without
        // replaying credentials or interpreting a refusal as authorization.
        if failed && reply["type"] == "error" && reply["error_type"] == "error" {
            reply = exchange(&mut self.io, Request::CancelSession)?;
        }
        if reply["type"] != "success" {
            return Err(invalid());
        }
        Ok(Reply::Reset(failed))
    }

    pub fn handle(&mut self, action: Action) -> io::Result<Reply> {
        let mut response = match (action, self.pending) {
            (Action::Begin(name, desktop), None) if account(&name) => {
                self.pending = Some(desktop);
                exchange(&mut self.io, Request::CreateSession { username: &name })?
            }
            (Action::Answer(answer), Some(_)) if answer.len() <= 512 => exchange(
                &mut self.io,
                Request::PostAuthMessageResponse {
                    response: Some(&answer),
                },
            )?,
            (Action::Cancel, Some(_)) => return self.reset(false),
            _ => return Err(invalid()),
        };
        // Bound unsolicited messages; never infer success from a prompt.
        for _ in 0..32 {
            match response["type"].as_str() {
                Some("success") => {
                    let desktop = self.pending.take().ok_or_else(invalid)?;
                    let start = exchange(&mut self.io, desktop.launch())?;
                    return match start["type"].as_str() {
                        Some("success") => Ok(Reply::Started),
                        Some("error") => self.reset(true),
                        _ => Err(invalid()),
                    };
                }
                Some("error") => return self.reset(true),
                Some("auth_message") => match response["auth_message_type"].as_str() {
                    Some(kind @ ("visible" | "secret")) => {
                        let text = response["auth_message"]
                            .as_str()
                            .ok_or_else(invalid)?
                            .chars()
                            .filter(|c| !c.is_control())
                            .take(160)
                            .collect();
                        return Ok(Reply::Prompt {
                            text,
                            hidden: kind == "secret",
                        });
                    }
                    Some("info" | "error") => {
                        response = exchange(
                            &mut self.io,
                            Request::PostAuthMessageResponse { response: None },
                        )?;
                    }
                    _ => return Err(invalid()),
                },
                _ => return Err(invalid()),
            }
        }
        Err(invalid())
    }
}

/// Only an explicit Connect may open a fresh transport. A failed exchange
/// disposes of the entire conversation, including any pending desktop.
pub fn serve<T: Read + Write>(
    actions: std::sync::mpsc::Receiver<Action>,
    mut open: impl FnMut() -> io::Result<T>,
    mut respond: impl FnMut(Reply) -> bool,
) {
    let mut broker: Option<Broker<T>> = None;
    for action in actions {
        let result = match (&mut broker, action) {
            (None, Action::Connect) => open().map(|stream| {
                broker = Some(Broker::new(stream));
                Reply::Reset(false)
            }),
            (Some(current), action) => current.handle(action),
            (None, _) => Err(invalid()),
        };
        let reply = result.unwrap_or_else(|_| {
            broker = None;
            Reply::Unavailable
        });
        let started = reply == Reply::Started;
        if !respond(reply) || started {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_dedicated_non_root_accounts_can_ask_for_authentication() {
        let users = "root:x:0:0::/:/bin/sh\ngreeter:x:626:626::/:/bin/false\nordinary:x:1000:1000::/:/bin/sh";
        assert!(dedicated(users, 626));
        assert!(!dedicated(users, 1000));
        assert!(!dedicated("greeter:x:0:0::/:/bin/sh", 0));
        assert!(!dedicated("not-greeter:x:626:626", 626));
        assert!(!dedicated("greeter:x:bad:626", 626));
    }
}
