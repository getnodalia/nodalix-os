//! The command line: the subset of options other terminals take, so that `xdg-terminal-exec`,
//! launchers and "Open in terminal" entries can start Terminal the way they start any other.

use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// What a start asks for.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Launch {
    /// Where the first shell starts. `None`: the home folder.
    pub working_dir: Option<PathBuf>,
    /// Run this instead of the shell (`-e`, or everything after `--`).
    pub command: Option<Vec<String>>,
    /// A fixed title for the tab; otherwise the tab follows the program.
    pub title: Option<String>,
    /// Open a tab in the running window instead of a new window.
    pub new_tab: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    /// An option that needs a value was the last word.
    MissingValue(String),
    /// `-e` or `--` with nothing after it.
    EmptyCommand,
    /// An option Terminal does not have.
    Unknown(String),
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingValue(o) => write!(f, "{o} needs a value"),
            Self::EmptyCommand => write!(f, "no command after -e or --"),
            Self::Unknown(o) => write!(f, "unknown option {o}"),
        }
    }
}

impl std::error::Error for ParseError {}

/// What starts the one word a running Terminal is handed another start in. It survives being
/// passed along as an address, which plain words such as `-e` would not.
const HANDOVER: &str = "nodalix-launch:";

impl Launch {
    /// This start, asked from `cwd`, as one word.
    pub fn encode(&self, cwd: Option<&std::path::Path>) -> String {
        let mut launch = self.clone();
        launch.working_dir = match (&launch.working_dir, cwd) {
            (Some(dir), Some(cwd)) => Some(cwd.join(dir)),
            (None, cwd) => cwd.map(std::path::Path::to_path_buf),
            (dir, None) => dir.clone(),
        };
        let json = serde_json::to_string(&launch).unwrap_or_default();
        let hex: String = json.bytes().map(|b| format!("{b:02x}")).collect();
        format!("{HANDOVER}{hex}")
    }

    /// The start a word made by [`Launch::encode`] says.
    pub fn decode(word: &str) -> Option<Launch> {
        let hex = word.strip_prefix(HANDOVER)?.as_bytes();
        let bytes = hex
            .chunks(2)
            .map(|pair| {
                let pair = std::str::from_utf8(pair).ok()?;
                u8::from_str_radix(pair, 16).ok()
            })
            .collect::<Option<Vec<u8>>>()?;
        serde_json::from_slice(&bytes).ok()
    }
}

/// Reads the words after the program name. Everything after `-e` or `--` belongs to the command,
/// so `terminal -e htop -d 5` runs `htop -d 5`.
pub fn parse_args<I, S>(args: I) -> Result<Launch, ParseError>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut words = args.into_iter().map(Into::into);
    let mut launch = Launch::default();
    while let Some(word) = words.next() {
        let (name, inline) = match word.split_once('=') {
            Some((n, v)) if n.starts_with("--") => (n.to_string(), Some(v.to_string())),
            _ => (word.clone(), None),
        };
        match name.as_str() {
            "-e" | "--command" | "--" | "-x" | "--execute" => {
                let rest: Vec<String> = inline.into_iter().chain(words.by_ref()).collect();
                if rest.is_empty() {
                    return Err(ParseError::EmptyCommand);
                }
                launch.command = Some(rest);
            }
            "-w" | "--working-directory" | "--workdir" => {
                let value = inline
                    .or_else(|| words.next())
                    .ok_or(ParseError::MissingValue(name))?;
                launch.working_dir = Some(PathBuf::from(value));
            }
            "-T" | "--title" => {
                let value = inline
                    .or_else(|| words.next())
                    .ok_or(ParseError::MissingValue(name))?;
                launch.title = Some(value);
            }
            "--tab" => launch.new_tab = true,
            "--window" => launch.new_tab = false,
            // Options other terminals take and a session launcher may still pass.
            "--wait" | "--hold" => {}
            other => return Err(ParseError::Unknown(other.to_string())),
        }
    }
    Ok(launch)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(words: &[&str]) -> Result<Launch, ParseError> {
        parse_args(words.iter().copied())
    }

    #[test]
    fn no_arguments_is_a_plain_shell() {
        assert_eq!(parse(&[]), Ok(Launch::default()));
    }

    #[test]
    fn working_directory_in_both_spellings() {
        for words in [
            &["--working-directory", "/tmp"][..],
            &["--working-directory=/tmp"],
            &["-w", "/tmp"],
        ] {
            assert_eq!(
                parse(words).unwrap().working_dir,
                Some(PathBuf::from("/tmp"))
            );
        }
    }

    #[test]
    fn a_command_takes_everything_after_it() {
        let l = parse(&["-e", "htop", "-d", "5"]).unwrap();
        assert_eq!(
            l.command,
            Some(vec!["htop".into(), "-d".into(), "5".into()])
        );
        let l = parse(&["-w", "/tmp", "--", "ls", "-w", "x"]).unwrap();
        assert_eq!(l.working_dir, Some(PathBuf::from("/tmp")));
        assert_eq!(l.command, Some(vec!["ls".into(), "-w".into(), "x".into()]));
    }

    #[test]
    fn a_command_keeps_equals_signs() {
        let l = parse(&["-e", "env", "A=b"]).unwrap();
        assert_eq!(l.command, Some(vec!["env".into(), "A=b".into()]));
    }

    #[test]
    fn mistakes_are_errors_not_panics() {
        assert_eq!(parse(&["-e"]), Err(ParseError::EmptyCommand));
        assert_eq!(parse(&["--"]), Err(ParseError::EmptyCommand));
        assert_eq!(
            parse(&["--title"]),
            Err(ParseError::MissingValue("--title".into()))
        );
        assert_eq!(
            parse(&["--bogus"]),
            Err(ParseError::Unknown("--bogus".into()))
        );
    }

    #[test]
    fn a_start_is_handed_over_as_one_word() {
        let launch = parse(&["-w", "sub", "--title", "ñ t", "--", "ls", "-l", "a b"]).unwrap();
        let word = launch.encode(Some(std::path::Path::new("/home/a")));
        assert!(word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ":-".contains(c)));
        let back = Launch::decode(&word).unwrap();
        assert_eq!(back.working_dir, Some(PathBuf::from("/home/a/sub")));
        assert_eq!(back.command, launch.command);
        assert_eq!(back.title, launch.title);
        assert_eq!(
            Launch::decode(&Launch::default().encode(Some(std::path::Path::new("/tmp"))))
                .and_then(|l| l.working_dir),
            Some(PathBuf::from("/tmp"))
        );
        assert_eq!(Launch::decode("nodalix-launch:zz"), None);
        assert_eq!(Launch::decode("/some/file"), None);
    }

    #[test]
    fn title_and_tab() {
        let l = parse(&["--title=Logs", "--tab"]).unwrap();
        assert_eq!(l.title.as_deref(), Some("Logs"));
        assert!(l.new_tab);
    }

    /// `xdg-terminal-exec` passes every option the desktop entry declares, so an entry that
    /// declares one we do not have makes the launch fail.
    #[test]
    fn the_desktop_entry_only_advertises_options_we_accept() {
        let entry = include_str!("../../../data/os.nodalix.Terminal.desktop");
        let options: Vec<&str> = entry
            .lines()
            .filter(|line| line.starts_with("X-TerminalArg"))
            .filter_map(|line| line.split_once('=').map(|(_, option)| option))
            .collect();
        assert!(!options.is_empty());
        for option in options {
            let words = match option {
                "-e" => vec!["-e".to_string(), "true".to_string()],
                joined if joined.ends_with('=') => vec![format!("{joined}value")],
                split => vec![split.to_string(), "value".to_string()],
            };
            assert!(parse_args(words).is_ok(), "{option} is not accepted");
        }
    }
}
