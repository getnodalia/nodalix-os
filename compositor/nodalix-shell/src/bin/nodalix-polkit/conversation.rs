// SPDX-License-Identifier: GPL-3.0-or-later
//! One request's exchange with polkit's helper, on a thread of its own: it waits on the
//! helper for what it asks and on the window for what is answered.

use std::{
    io::{self, BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
    path::Path,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
};

use nodalix_shell::secret::Secret;

use crate::helper::{Said, read};

/// Where newer polkit listens; older ones have only the program.
const SOCKET: &str = "/run/polkit/agent-helper.socket";
const HELPER: &str = "/usr/lib/polkit-1/polkit-agent-helper-1";

/// Speaks with one helper until its verdict, passing on what it says and answering what it
/// asks.
fn talk(
    from: impl Read,
    mut to: impl Write,
    answers: &mpsc::Receiver<Secret>,
    tell: &impl Fn(Option<Said>),
) -> io::Result<bool> {
    for line in BufReader::new(from).lines() {
        let said = read(&line?).ok_or_else(|| io::Error::other("not what a helper says"))?;
        match said {
            Said::Verdict(right) => return Ok(right),
            Said::Note(_) => tell(Some(said)),
            Said::Ask { .. } => {
                tell(Some(said));
                let answer = answers
                    .recv()
                    .map_err(|_| io::Error::from(io::ErrorKind::ConnectionAborted))?;
                to.write_all(answer.0.as_bytes())?;
                to.write_all(b"\n")?;
                to.flush()?;
            }
        }
    }
    Ok(false)
}

/// Reaches a helper for one user and hands it the request.
fn once(
    user: &str,
    cookie: &str,
    answers: &mpsc::Receiver<Secret>,
    tell: &impl Fn(Option<Said>),
) -> io::Result<bool> {
    if Path::new(SOCKET).exists() {
        let mut socket = UnixStream::connect(SOCKET)?;
        writeln!(socket, "{user}")?;
        writeln!(socket, "{cookie}")?;
        return talk(socket.try_clone()?, socket, answers, tell);
    }
    let mut helper = Command::new(HELPER)
        .arg(user)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let (Some(mut to), Some(from)) = (helper.stdin.take(), helper.stdout.take()) else {
        return Err(io::Error::other("the helper has nowhere to talk"));
    };
    writeln!(to, "{cookie}")?;
    let verdict = talk(from, to, answers, tell);
    // Its pipes are closed by now, so it has nothing left to wait for.
    helper.wait()?;
    verdict
}

pub struct Conversation {
    answers: mpsc::Sender<Secret>,
}

impl Conversation {
    /// Starts talking. A wrong password starts over, up to `tries` times. `tell` is given
    /// what the helper says, and nothing once there is no going on.
    pub fn start(
        user: String,
        cookie: String,
        tries: u32,
        tell: impl Fn(Option<Said>) + Send + 'static,
    ) -> Self {
        let (answers, asked) = mpsc::channel();
        thread::spawn(move || {
            for _ in 0..tries {
                match once(&user, &cookie, &asked, &tell) {
                    Ok(true) => return tell(Some(Said::Verdict(true))),
                    Ok(false) => tell(Some(Said::Verdict(false))),
                    // The window was closed: nothing is wrong.
                    Err(error) if error.kind() == io::ErrorKind::ConnectionAborted => return,
                    Err(error) => {
                        tracing::warn!(%error, "polkit's helper did not answer");
                        break;
                    }
                }
            }
            tell(None);
        });
        Self { answers }
    }

    pub fn answer(&self, password: Secret) {
        if self.answers.send(password).is_err() {
            tracing::warn!("nothing is waiting for the password");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    fn exchange(helper: &str, answers: &[&str]) -> (io::Result<bool>, String, Vec<Said>) {
        let (sender, asked) = mpsc::channel();
        for answer in answers {
            sender
                .send(Secret((*answer).to_owned().into()))
                .expect("kept");
        }
        drop(sender);
        let heard = RefCell::new(Vec::new());
        let mut written = Vec::new();
        let verdict = talk(helper.as_bytes(), &mut written, &asked, &|said| {
            heard.borrow_mut().extend(said);
        });
        let written = String::from_utf8(written).expect("text");
        (verdict, written, heard.into_inner())
    }

    #[test]
    fn each_question_gets_its_answer_until_the_verdict() {
        let (verdict, written, heard) = exchange(
            "PAM_TEXT_INFO Hola\nPAM_PROMPT_ECHO_OFF Password: \nSUCCESS\nlo de después\n",
            &["clave"],
        );
        assert!(verdict.expect("a verdict"));
        assert_eq!(written, "clave\n");
        assert_eq!(heard.len(), 2);
    }

    #[test]
    fn only_success_is_a_yes() {
        let asks = "PAM_PROMPT_ECHO_OFF Password: \n";
        let (verdict, ..) = exchange(&format!("{asks}FAILURE\n"), &["mala"]);
        assert!(!verdict.expect("a verdict"));
        // A helper that stops talking has not said yes.
        let (verdict, ..) = exchange(asks, &["clave"]);
        assert!(!verdict.expect("a verdict"));
        // Nor one that says something else.
        assert!(exchange("SI CLARO\n", &[]).0.is_err());
        // And a window that goes away ends it.
        assert!(exchange(&format!("{asks}SUCCESS\n"), &[]).0.is_err());
    }
}
