// SPDX-License-Identifier: GPL-3.0-or-later
//! Manage only the LocalSend process started by this session. Discovery, device
//! selection, encryption and approval all stay with the official client.

use std::{
    io,
    os::unix::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
};

const UNIT: &str = "nodalix-share.service";
const ID: &str = "org.localsend.localsend_app";
const FLATPAK: &str = "/usr/bin/flatpak";

fn succeeds(command: &mut Command) -> bool {
    command
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn client() -> Option<Command> {
    for name in [
        "/usr/bin/localsend",
        "/usr/bin/localsend_app",
        "/opt/localsend/localsend_app",
    ] {
        if Path::new(name).is_file() {
            return Some(Command::new(name));
        }
    }
    if succeeds(Command::new(FLATPAK).args(["info", ID])) {
        let mut command = Command::new(FLATPAK);
        command.args(["run", ID]);
        return Some(command);
    }
    None
}

fn control(action: &str) -> bool {
    succeeds(Command::new("systemctl").args(["--user", action, UNIT]))
}

pub fn active() -> Option<bool> {
    if control("is-active") {
        Some(true)
    } else {
        client().map(|_| false)
    }
}

pub fn switch(on: bool) -> (Option<bool>, bool) {
    let ok = control(if on { "start" } else { "stop" });
    let state = active();
    (state, !ok || state != Some(on))
}

pub fn service() -> io::Error {
    match client() {
        Some(mut command) => command.arg("--hidden").exec(),
        None => io::Error::new(io::ErrorKind::NotFound, "LocalSend"),
    }
}

fn ordinary(file: &Path) -> bool {
    file.is_absolute() && file.symlink_metadata().is_ok_and(|m| m.is_file())
}

pub fn send(file: &Path) -> io::Result<()> {
    if !ordinary(file) || !control("is-active") {
        return Err(io::Error::other("LocalSend inactive or file unavailable"));
    }
    let mut command = client().ok_or_else(|| io::Error::other("LocalSend unavailable"))?;
    // A second invocation hands this one absolute path to the running client.
    // No URL interpretation, shell expansion or automatic recipient.
    let mut child = command.arg(file).spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn rejects_options_directories_and_links() {
        assert!(!super::ordinary(std::path::Path::new("--hidden")));
        assert!(!super::ordinary(&std::env::temp_dir()));
        let path = std::env::current_exe().unwrap();
        assert!(super::ordinary(&path));
        let link = std::env::temp_dir().join(format!("nodalix-share-{}", std::process::id()));
        std::os::unix::fs::symlink(path, &link).unwrap();
        let accepted = super::ordinary(&link);
        std::fs::remove_file(link).unwrap();
        assert!(!accepted);
    }
}
