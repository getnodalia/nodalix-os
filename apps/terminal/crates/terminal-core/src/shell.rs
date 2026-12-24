//! Which program a new tab runs.

use std::path::{Path, PathBuf};

/// The user's shell: `$SHELL` when it names an executable file, otherwise `/bin/sh`.
pub fn login_shell(shell_var: Option<&str>) -> PathBuf {
    shell_var
        .map(PathBuf::from)
        .filter(|p| p.is_absolute() && is_executable(p))
        .unwrap_or_else(|| PathBuf::from("/bin/sh"))
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Variables that describe how Terminal itself was started, not the shell it runs.
const NOT_FOR_THE_SHELL: &[&str] = &[
    "DESKTOP_STARTUP_ID",
    "XDG_ACTIVATION_TOKEN",
    "GIO_LAUNCHED_DESKTOP_FILE",
    "GIO_LAUNCHED_DESKTOP_FILE_PID",
    "NOTIFY_SOCKET",
];

/// What makes programs use colour, added to the environment of a new shell.
pub const ADDED_ENV: [(&str, &str); 3] = [
    ("TERM", "xterm-256color"),
    ("COLORTERM", "truecolor"),
    ("TERM_PROGRAM", "nodalix-terminal"),
];

/// How to run `argv` with the environment a new shell should have: ours, minus what only
/// concerns the launch and what the emulation adds as if it were Alacritty.
pub fn command(argv: &[String]) -> (String, Vec<String>) {
    let (program, rest) = match argv.split_first() {
        Some((program, rest)) => (program.clone(), rest),
        None => ("/bin/sh".to_string(), &[][..]),
    };
    // `env` would read a name with `=` as a variable to set.
    if program.contains('=') {
        return (program, rest.to_vec());
    }
    let mut words = Vec::new();
    for name in NOT_FOR_THE_SHELL
        .iter()
        .chain(&["ALACRITTY_WINDOW_ID", "WINDOWID"])
    {
        words.push("-u".to_string());
        words.push((*name).to_string());
    }
    words.push("--".to_string());
    words.push(program);
    words.extend(rest.iter().cloned());
    ("/usr/bin/env".to_string(), words)
}

/// The name of the program for a tab title: `/usr/bin/fish` is `fish`.
pub fn program_name(argv: &[String]) -> String {
    argv.first()
        .and_then(|a| Path::new(a).file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falls_back_to_sh() {
        assert_eq!(login_shell(None), PathBuf::from("/bin/sh"));
        assert_eq!(login_shell(Some("fish")), PathBuf::from("/bin/sh"));
        assert_eq!(
            login_shell(Some("/no/such/shell")),
            PathBuf::from("/bin/sh")
        );
        assert_eq!(login_shell(Some("/etc")), PathBuf::from("/bin/sh"));
    }

    #[test]
    fn uses_an_executable_shell() {
        assert_eq!(login_shell(Some("/bin/sh")), PathBuf::from("/bin/sh"));
    }

    #[test]
    fn the_shell_does_not_get_what_concerns_the_launch() {
        let (program, words) = command(&["/usr/bin/fish".into(), "-l".into()]);
        assert_eq!(program, "/usr/bin/env");
        let after = words
            .iter()
            .position(|w| w == "--")
            .expect("the end of options");
        assert_eq!(words[after + 1..], ["/usr/bin/fish", "-l"]);
        assert!(words[..after]
            .windows(2)
            .any(|w| w == ["-u", "DESKTOP_STARTUP_ID"]));
        assert_eq!(command(&["a=b".into()]), ("a=b".into(), Vec::new()));
    }

    #[test]
    fn program_names() {
        assert_eq!(program_name(&["/usr/bin/fish".into()]), "fish");
        assert_eq!(program_name(&["htop".into(), "-d".into()]), "htop");
        assert_eq!(program_name(&[]), "");
    }
}
