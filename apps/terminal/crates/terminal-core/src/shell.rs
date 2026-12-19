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

/// The environment of a new shell, as `NAME=value` words: ours, minus what only concerns the
/// launch, plus what makes programs use colour.
pub fn child_env(vars: impl IntoIterator<Item = (String, String)>) -> Vec<String> {
    let mut env: Vec<(String, String)> = vars
        .into_iter()
        .filter(|(k, _)| !NOT_FOR_THE_SHELL.contains(&k.as_str()))
        .filter(|(k, _)| !matches!(k.as_str(), "TERM" | "COLORTERM" | "TERM_PROGRAM"))
        .collect();
    env.push(("TERM".into(), "xterm-256color".into()));
    env.push(("COLORTERM".into(), "truecolor".into()));
    env.push(("TERM_PROGRAM".into(), "nodalix-terminal".into()));
    env.into_iter().map(|(k, v)| format!("{k}={v}")).collect()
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
    fn the_shell_gets_colour_and_not_the_launch() {
        let env = child_env([
            ("HOME".to_string(), "/home/a".to_string()),
            ("TERM".to_string(), "dumb".to_string()),
            ("DESKTOP_STARTUP_ID".to_string(), "x".to_string()),
        ]);
        assert!(env.contains(&"HOME=/home/a".to_string()));
        assert!(env.contains(&"TERM=xterm-256color".to_string()));
        assert!(env.contains(&"COLORTERM=truecolor".to_string()));
        assert!(!env.iter().any(|w| w.starts_with("DESKTOP_STARTUP_ID")));
        assert_eq!(env.iter().filter(|w| w.starts_with("TERM=")).count(), 1);
    }

    #[test]
    fn program_names() {
        assert_eq!(program_name(&["/usr/bin/fish".into()]), "fish");
        assert_eq!(program_name(&["htop".into(), "-d".into()]), "htop");
        assert_eq!(program_name(&[]), "");
    }
}
