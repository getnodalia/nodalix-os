// SPDX-License-Identifier: GPL-3.0-or-later
//! Whether a password is this person's, which the system says through PAM.

use std::{
    ffi::{OsStr, OsString},
    path::Path,
    process::Command,
};

use nonstick::{AuthnFlags, ConversationAdapter, ErrorCode, Transaction, TransactionBuilder};

/// The rules of the lock, where they are installed, and else those of logging in.
fn service() -> &'static str {
    if Path::new("/etc/pam.d/nodalix-lock").exists() {
        "nodalix-lock"
    } else {
        "login"
    }
}

/// Answers PAM's question for the password, and nothing else.
struct Password<'a>(&'a str);

impl ConversationAdapter for Password<'_> {
    fn prompt(&self, _: impl AsRef<OsStr>) -> nonstick::Result<OsString> {
        Err(ErrorCode::ConversationError)
    }

    fn masked_prompt(&self, _: impl AsRef<OsStr>) -> nonstick::Result<OsString> {
        Ok(self.0.into())
    }

    fn error_msg(&self, message: impl AsRef<OsStr>) {
        tracing::warn!(pam_error = ?message.as_ref(), "authentication error");
    }

    fn info_msg(&self, _: impl AsRef<OsStr>) {}
}

pub fn check(user: &str, password: &str) -> nonstick::Result<()> {
    let mut asking = TransactionBuilder::new_with_service(service())
        .username(user)
        .build(Password(password).into_conversation())?;
    asking.authenticate(AuthnFlags::empty())
}

fn said(program: &str, arguments: &[&str]) -> Option<String> {
    let output = Command::new(program).args(arguments).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    let text = text.trim();
    (output.status.success() && !text.is_empty()).then(|| text.to_owned())
}

/// The account this runs as, and the name its owner goes by.
pub fn person() -> Option<(String, String)> {
    let account = said("id", &["-un"])?;
    let full = said("getent", &["passwd", &account])
        .and_then(|line| line.split(':').nth(4).map(str::to_owned))
        .and_then(|about| about.split(',').next().map(str::to_owned))
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| account.clone());
    Some((account, full))
}
