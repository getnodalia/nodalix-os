// SPDX-License-Identifier: GPL-3.0-or-later
//! Which programs are Nodalix's own shell. Only they are offered what would let any other
//! program watch what is open, draw over everything or lock the session.

use std::{os::unix::fs::MetadataExt, path::Path};

use smithay::reexports::wayland_server::{Client, DisplayHandle};

use crate::state::ClientState;

/// The programs that make up the shell, built and installed next to the engine.
const PARTS: [&str; 12] = [
    "nodalix-capture",
    "nodalix-clock",
    "nodalix-dock",
    "nodalix-idle",
    "nodalix-launcher",
    "nodalix-lock",
    "nodalix-menu",
    "nodalix-notifications",
    "nodalix-osd",
    "nodalix-panel",
    "nodalix-polkit",
    "nodalix-quick",
];

/// The system's service that shares screens with programs, after asking the person.
const PORTAL: &str = "/usr/lib/xdg-desktop-portal-wlr";

/// Whether two paths lead to the same file.
fn same_file(one: &Path, other: &Path) -> bool {
    let identity = |path: &Path| {
        std::fs::metadata(path)
            .ok()
            .map(|file| (file.dev(), file.ino()))
    };
    identity(one).is_some_and(|one| identity(other) == Some(one))
}

/// Whether `program` is one of the shell's files in `folder`. It is the file itself that is
/// compared, so a copy, or a namesake inside a sandbox, is not taken for one.
pub fn is_part(program: &Path, folder: &Path) -> bool {
    PARTS
        .iter()
        .any(|part| same_file(program, &folder.join(part)))
}

/// Notes, as a program connects, whether it is one of the shell's. `NODALIX_OPEN_SHELL=1`
/// lets any program in, for those who want another bar or launcher.
pub fn greet(client: &Client, display: &DisplayHandle) {
    let open = std::env::var_os("NODALIX_OPEN_SHELL").is_some_and(|value| value == "1");
    let program = client
        .get_credentials(display)
        .ok()
        .map(|credentials| format!("/proc/{}/exe", credentials.pid));
    let own = || {
        let folder = std::env::current_exe().ok()?.parent()?.to_path_buf();
        Some(is_part(Path::new(program.as_ref()?), &folder))
    };
    let trusted = open || own().unwrap_or(false);
    let portal = program
        .as_ref()
        .is_some_and(|program| same_file(Path::new(program), Path::new(PORTAL)));
    if let Some(data) = client.get_data::<ClientState>() {
        // Set once, before anything the program sends is read.
        let _ = data.shell.set(trusted);
        let _ = data.portal.set(portal);
    }
}

/// Whether a connected program may take pictures of the screens.
pub fn may_capture(client: &Client) -> bool {
    of_the_shell(client)
        || client
            .get_data::<ClientState>()
            .is_some_and(|data| data.portal.get() == Some(&true))
}

/// Whether a connected program is offered what is only the shell's.
pub fn of_the_shell(client: &Client) -> bool {
    client
        .get_data::<ClientState>()
        .is_some_and(|data| data.shell.get() == Some(&true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_shells_own_files_are_its_parts() {
        let root = std::env::temp_dir().join(format!("nodalix-trust-{}", std::process::id()));
        let folder = root.join("bin");
        let elsewhere = root.join("sandbox");
        std::fs::create_dir_all(&folder).expect("a folder");
        std::fs::create_dir_all(&elsewhere).expect("a folder");
        for file in [
            folder.join("nodalix-panel"),
            folder.join("waybar"),
            elsewhere.join("nodalix-panel"),
        ] {
            std::fs::write(file, "a program").expect("a file");
        }
        let link = root.join("exe");
        std::os::unix::fs::symlink(folder.join("nodalix-panel"), &link).expect("a link");
        // As /proc tells of a running program.
        assert!(is_part(&link, &folder));
        assert!(!is_part(&elsewhere.join("nodalix-panel"), &folder));
        assert!(!is_part(&folder.join("waybar"), &folder));
        assert!(!is_part(&root.join("gone"), &folder));
        std::fs::remove_dir_all(root).expect("cleaned up");
    }
}
