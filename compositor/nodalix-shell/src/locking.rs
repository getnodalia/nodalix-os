// SPDX-License-Identifier: GPL-3.0-or-later
//! The lock client reports the compositor's confirmation on its own pipe.
//! Only the waiting caller may run the continuation, never a late reader.

use std::{
    io::{self, Read},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

pub const READY: &[u8; 7] = b"locked\n";

/// Wait on a worker, away from the Wayland event loop. The lock continues
/// independently until the user unlocks, even if this caller times out.
pub fn when_locked(then: impl FnOnce()) -> io::Result<()> {
    let path = std::env::current_exe()?.with_file_name("nodalix-lock");
    let mut command = Command::new(path);
    command.env_remove("NODALIX_PANEL_STRIP");
    run(command, Duration::from_secs(3), then)
}

fn confirm(mut pipe: impl Read) -> io::Result<()> {
    let mut reply = [0; READY.len()];
    pipe.read_exact(&mut reply)?;
    if &reply != READY {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unexpected lock reply",
        ));
    }
    Ok(())
}

fn run(mut command: Command, timeout: Duration, then: impl FnOnce()) -> io::Result<()> {
    let (send, receive) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("screen-lock".into())
        .spawn(move || {
            let child = command.stdin(Stdio::null()).stdout(Stdio::piped()).spawn();
            let mut child = match child {
                Ok(child) => child,
                Err(error) => {
                    let _ = send.send(Err(error));
                    return;
                }
            };
            let result = child
                .stdout
                .take()
                .ok_or_else(|| io::Error::other("missing lock pipe"))
                .and_then(confirm);
            let _ = send.send(result);
            let _ = child.wait();
        })?;
    match receive.recv_timeout(timeout) {
        Ok(result) => result?,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "lock confirmation timed out",
            ));
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "lost lock worker",
            ));
        }
    }
    then();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(script: &str) -> Command {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn only_a_complete_lock_reply_counts() {
        for reply in [
            "",
            "locked",
            "unlocked\n",
            "denied\n",
            "lockeD\n",
            "locked!",
        ] {
            assert!(confirm(reply.as_bytes()).is_err());
        }
        assert!(confirm(b"loc".as_slice().chain(b"ked\n".as_slice())).is_ok());
    }

    #[test]
    fn a_private_pipe_confirms_the_action_only_once() {
        let mut calls = 0;
        let command = client("printf 'locked\\nlocked\\n'");
        run(command, Duration::from_secs(3), || calls += 1).unwrap();
        assert_eq!(calls, 1);
    }

    #[test]
    fn a_missing_or_refusing_client_never_runs_the_action() {
        for command in [
            Command::new("/dev/null/nodalix-lock"),
            client("exit 0"),
            client("exit 1"),
            client("printf 'locked'"),
            client("printf 'denied\\n'"),
        ] {
            let result = run(command, Duration::from_secs(3), || {
                panic!("unconfirmed action")
            });
            assert!(result.is_err());
        }
    }

    #[test]
    fn a_late_reply_cannot_schedule_the_action() {
        let command = client("sleep 0.15; printf 'locked\\n'");
        let result = run(command, Duration::from_millis(5), || panic!("late action"));
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
    }
}
