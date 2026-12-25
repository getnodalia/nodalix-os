//! What another program asks when it wants the user to choose files: open some, save one, or
//! pick a folder for several. The window that asks is the app's; what it may show, what the answer
//! is made of and where it starts are decided here.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::names::{self, NameError};

/// One way of saying which files a filter lets through.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rule {
    /// A shell pattern on the name: `*.png`, `*.[jJ][pP][gG]`.
    Glob(String),
    /// A MIME type, `image/png`, or a family, `image/*`.
    Mime(String),
}

/// A named set of rules: a file that any of them lets through is shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Filter {
    pub name: String,
    pub rules: Vec<Rule>,
}

impl Filter {
    /// Whether a file of this name shows. `is_a` says whether the file's type is (a kind of) the
    /// MIME type given, which only the desktop knows.
    pub fn shows(&self, name: &str, is_a: impl Fn(&str) -> bool) -> bool {
        self.rules.iter().any(|rule| match rule {
            Rule::Glob(pattern) => glob(pattern, name),
            Rule::Mime(mime) => is_a(mime),
        })
    }
}

/// Matches a shell pattern (`*`, `?`, `[abc]`, `[a-z]`, `[!a]`) against a whole name. Case
/// matters: programs that do not want it to write `[pP][nN][gG]`.
pub fn glob(pattern: &str, name: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let name: Vec<char> = name.chars().collect();
    // Where to come back to when what follows the last `*` does not fit: the pattern after it,
    // and one more character of the name given to the star.
    let mut star: Option<(usize, usize)> = None;
    let (mut p, mut n) = (0, 0);
    while n < name.len() {
        if pattern.get(p) == Some(&'*') {
            star = Some((p + 1, n));
            p += 1;
            continue;
        }
        if let Some(next) = one(&pattern, p, name[n]) {
            p = next;
            n += 1;
        } else if let Some((after, taken)) = star {
            star = Some((after, taken + 1));
            p = after;
            n = taken + 1;
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

/// Matches one character against the pattern at `at`; where the pattern goes on if it does.
fn one(pattern: &[char], at: usize, c: char) -> Option<usize> {
    match *pattern.get(at)? {
        '?' => Some(at + 1),
        '[' => {
            let mut i = at + 1;
            let negated = matches!(pattern.get(i), Some('!' | '^'));
            if negated {
                i += 1;
            }
            let mut found = false;
            let mut first = true;
            // A `]` that comes first is one of the characters.
            while let Some(&a) = pattern.get(i) {
                if a == ']' && !first {
                    return (found != negated).then_some(i + 1);
                }
                first = false;
                if pattern.get(i + 1) == Some(&'-') && pattern.get(i + 2).is_some_and(|&b| b != ']')
                {
                    found |= (a..=pattern[i + 2]).contains(&c);
                    i += 3;
                } else {
                    found |= a == c;
                    i += 1;
                }
            }
            // No closing bracket: the `[` is just a character.
            (c == '[').then_some(at + 1)
        }
        other => (other == c).then_some(at + 1),
    }
}

/// The label of a button as programs send it: `_Open` marks the key with an underscore, and `__`
/// is an underscore.
pub fn label(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '_' {
            out.push(c);
        } else if chars.next_if_eq(&'_').is_some() {
            out.push('_');
        }
    }
    out
}

/// Where a file saved under `name` in `dir` goes. The name is a name, not a path.
pub fn save_target(dir: &Path, name: &str) -> Result<PathBuf, NameError> {
    names::validate(name)?;
    // Spaces the program put in its proposal are part of the name; `validate` trims to check.
    Ok(dir.join(name))
}

/// Where several files saved into `dir` go, in the order given. A name already taken, by a file
/// there or by one earlier in the list, gets a number. Only the last part of each name is used,
/// so a program cannot reach outside the folder the user chose.
pub fn save_all_targets(dir: &Path, wanted: &[String]) -> Vec<PathBuf> {
    let mut taken: Vec<PathBuf> = Vec::new();
    for name in wanted {
        let name = Path::new(name)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "file".to_owned());
        let mut target = names::unique_path(dir, &name);
        let mut n = 2;
        while taken.contains(&target) {
            let numbered = match name.rfind('.') {
                Some(dot) if dot > 0 => format!("{} ({n}){}", &name[..dot], &name[dot..]),
                _ => format!("{name} ({n})"),
            };
            target = names::unique_path(dir, &numbered);
            n += 1;
        }
        taken.push(target);
    }
    taken
}

/// The folder each program last chose a file in, so it starts there again.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct LastFolders(BTreeMap<String, PathBuf>);

impl LastFolders {
    pub fn parse(text: &str) -> Self {
        serde_json::from_str(text).unwrap_or_default()
    }

    pub fn to_text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// The folder for `app`; programs that do not say who they are share one.
    pub fn get(&self, app: &str) -> Option<&Path> {
        self.0.get(app).map(PathBuf::as_path)
    }

    pub fn set(&mut self, app: &str, folder: PathBuf) {
        self.0.insert(app.to_owned(), folder);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs_match_whole_names() {
        assert!(glob("*.png", "a.png"));
        assert!(glob("*.png", ".png"));
        assert!(!glob("*.png", "a.png.txt"));
        assert!(!glob("*.png", "a.PNG"));
        assert!(glob("*.[pP][nN][gG]", "Foto.PnG"));
        assert!(glob("*", ""));
        assert!(glob("a?c", "abc"));
        assert!(!glob("a?c", "ac"));
        assert!(glob("*a*b", "xxaxxab"));
        assert!(glob("IMG_[0-9][0-9].*", "IMG_42.jpg"));
        assert!(glob("[!a-c]*", "d"));
        assert!(!glob("[!a-c]*", "b"));
        assert!(glob("[]]", "]"));
        assert!(glob("a[", "a["));
        assert!(glob("*.tar.gz", "año.tar.gz"));
    }

    #[test]
    fn a_filter_shows_what_any_rule_lets_through() {
        let filter = Filter {
            name: "Images".into(),
            rules: vec![Rule::Mime("image/*".into()), Rule::Glob("*.raw".into())],
        };
        assert!(filter.shows("x.raw", |_| false));
        assert!(filter.shows("x", |mime| mime == "image/*"));
        assert!(!filter.shows("x.txt", |_| false));
    }

    #[test]
    fn mnemonics_leave_the_label() {
        assert_eq!(label("_Open"), "Open");
        assert_eq!(label("Save __as"), "Save _as");
        assert_eq!(label("Abrir"), "Abrir");
    }

    #[test]
    fn a_name_to_save_is_not_a_path() {
        let dir = Path::new("/home/u");
        assert_eq!(save_target(dir, "a.txt"), Ok(dir.join("a.txt")));
        assert_eq!(save_target(dir, "../a"), Err(NameError::HasSlash));
        assert_eq!(save_target(dir, ".."), Err(NameError::Reserved));
        assert_eq!(save_target(dir, " "), Err(NameError::Empty));
    }

    #[test]
    fn several_saved_files_never_land_on_each_other_or_outside() {
        let dir = std::env::temp_dir().join(format!("archivador-chooser-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "").unwrap();
        let wanted: Vec<String> = ["a.txt", "a.txt", "../../etc/b", ".."]
            .map(String::from)
            .to_vec();
        assert_eq!(
            save_all_targets(&dir, &wanted),
            [
                dir.join("a (2).txt"),
                dir.join("a (3).txt"),
                dir.join("b"),
                dir.join("file"),
            ]
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn last_folders_survive_a_round_trip_and_bad_files() {
        let mut last = LastFolders::default();
        last.set("org.example", PathBuf::from("/tmp"));
        let again = LastFolders::parse(&last.to_text());
        assert_eq!(again.get("org.example"), Some(Path::new("/tmp")));
        assert_eq!(again.get("other"), None);
        assert!(LastFolders::parse("{oops").get("x").is_none());
    }
}
