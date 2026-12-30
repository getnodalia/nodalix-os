// SPDX-License-Identifier: GPL-3.0-or-later
//! Hearing of changes from a program that writes a line for each, such as `gsettings monitor`.

use std::{
    io::{BufRead, BufReader},
    os::unix::process::CommandExt,
    process::{Child, Command, Stdio},
};

use smithay_client_toolkit::reexports::calloop::channel::{Channel, channel};

/// The program being listened to. It ends with whoever keeps this.
pub struct Watch(Child);

impl Drop for Watch {
    fn drop(&mut self) {
        // It may have ended already; there is nothing to do about either.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Starts `program` and says something on the channel for each line it writes.
pub fn lines(program: &str, arguments: &[&str]) -> Option<(Watch, Channel<()>)> {
    matching(program, arguments, |_| true)
}

/// As `lines`, but only the lines that `keep` picks are told of.
pub fn matching(
    program: &str,
    arguments: &[&str],
    keep: fn(&str) -> bool,
) -> Option<(Watch, Channel<()>)> {
    mapped(program, arguments, move |line| keep(line).then_some(()))
}

/// Pass parsed events straight to the loop so a burst of settings changes
/// does not have to launch a second command per notification.
pub fn mapped<T: Send + 'static>(
    program: &str,
    arguments: &[&str],
    parse: impl Fn(&str) -> Option<T> + Send + 'static,
) -> Option<(Watch, Channel<T>)> {
    let start = |mut command: Command| {
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .process_group(0)
            .spawn()
    };
    // `setpriv` has the kernel end the program if this part is killed without a goodbye.
    let mut tied = Command::new("setpriv");
    tied.args(["--pdeathsig", "TERM", "--", program])
        .args(arguments);
    let mut plain = Command::new(program);
    plain.args(arguments);
    let mut child = start(tied)
        .or_else(|_| start(plain))
        .map_err(|error| tracing::warn!(program, %error, "changes are not heard of"))
        .ok()?;
    let output = child.stdout.take()?;
    let (sender, channel) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(output).lines() {
            let Ok(line) = line else { break };
            if let Some(value) = parse(&line)
                && sender.send(value).is_err()
            {
                break;
            }
        }
    });
    Some((Watch(child), channel))
}
