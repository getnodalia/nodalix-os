// SPDX-License-Identifier: GPL-3.0-or-later
//! The installed applications, read from their `.desktop` files.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

/// What this session answers to in `OnlyShowIn` and `NotShowIn`.
const DESKTOPS: [&str; 2] = ["Nodalix", "GNOME"];

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// The file's name without `.desktop`: what its windows usually call themselves.
    pub id: String,
    /// What its windows call themselves when it is not that.
    pub wm_class: Option<String>,
    pub name: String,
    /// The program and its arguments.
    pub exec: Vec<String>,
    pub icon: Option<String>,
    pub folder: &'static str,
    /// The name and the keywords, ready to be searched.
    words: String,
}

/// Lower case without accents, so that typing is forgiving.
pub fn plain(text: &str) -> String {
    text.to_lowercase()
        .chars()
        // The same names also arrive in decomposed form on shared volumes.
        .filter(|c| {
            !matches!(
                c,
                '\u{300}' | '\u{301}' | '\u{302}' | '\u{303}' | '\u{308}' | '\u{327}'
            )
        })
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

/// Splits an `Exec` line into its arguments and drops the field codes, which stand for files
/// that are not being opened.
pub fn arguments(line: &str) -> Vec<String> {
    let mut all = Vec::new();
    let mut current = String::new();
    let mut started = false;
    let mut quoted = false;
    let mut characters = line.chars();
    while let Some(c) = characters.next() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            '\\' if quoted => current.extend(characters.next()),
            '%' => {
                if characters.next() == Some('%') {
                    current.push('%');
                    started = true;
                }
            }
            ' ' | '\t' if !quoted => {
                if started || !current.is_empty() {
                    all.push(std::mem::take(&mut current));
                }
                started = false;
            }
            other => current.push(other),
        }
    }
    if started || !current.is_empty() {
        all.push(current);
    }
    all
}

/// A single, stable home for every launcher. Prefer the actual installed
/// program to translated names, then the most specific desktop category.
fn folder(program: &str, categories: &str) -> &'static str {
    let binary = Path::new(program).file_name().and_then(|n| n.to_str());
    match binary.unwrap_or_default() {
        "nodalix-notes" | "nodalix-calendar" | "nodalix-reminders" => "Organización",
        "nodalix-vista" | "nodalix-screenshot" => "Imagen y vídeo",
        "nodalix-monitor" | "nodalix-settings" | "nodalix-store" => "Sistema",
        "nodalix-archivador" | "nodalix-calculator" => "Utilidades",
        "nodalix-maps" | "nodalix-weather" => "Explorar",
        "nodalix-editor" | "nodalix-terminal" => "Desarrollo",
        "brujula" => "Internet",
        _ => {
            let has = |tag: &str| categories.split(';').any(|value| value.trim() == tag);
            let groups: &[(&str, &[&str])] = &[
                ("Juegos", &["Game"]),
                ("Desarrollo", &["Development", "IDE", "TerminalEmulator"]),
                ("Ciencia", &["Science", "Engineering", "Education", "Math"]),
                ("Internet", &["Network", "WebBrowser", "Email", "Chat"]),
                ("Imagen y vídeo", &["Graphics", "Video", "Photography"]),
                ("Música", &["Audio", "AudioVideo", "Music"]),
                ("Organización", &["Office", "Calendar", "ProjectManagement"]),
                ("Sistema", &["Settings", "System"]),
                ("Utilidades", &["Utility", "FileManager", "Calculator"]),
            ];
            groups
                .iter()
                .find(|(_, tags)| tags.iter().any(|tag| has(tag)))
                .map_or("Otras", |(name, _)| *name)
        }
    }
}

/// An application that belongs in the list, or nothing for one that does not.
pub fn parse(text: &str, language: &str) -> Option<Entry> {
    let mut inside = false;
    let mut values = std::collections::HashMap::new();
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line == "[Desktop Entry]";
            continue;
        }
        if inside
            && !line.starts_with('#')
            && let Some((key, value)) = line.split_once('=')
        {
            values.insert(key.trim(), value.trim());
        }
    }
    let localised = |key: &str| {
        let short = language.split(['_', '.', '@']).next().unwrap_or_default();
        values
            .get(format!("{key}[{short}]").as_str())
            .or_else(|| values.get(key))
            .copied()
    };
    let yes = |key: &str| values.get(key) == Some(&"true");
    let listed = |key: &str| {
        values
            .get(key)
            .map(|list| list.split(';').any(|desktop| DESKTOPS.contains(&desktop)))
    };
    if values.get("Type") != Some(&"Application")
        || yes("NoDisplay")
        || yes("Hidden")
        // Programs for a terminal need one opened around them, which is not done yet.
        || yes("Terminal")
        || listed("OnlyShowIn") == Some(false)
        || listed("NotShowIn") == Some(true)
    {
        return None;
    }
    let name = localised("Name")?.to_owned();
    let exec = arguments(values.get("Exec")?);
    if exec.is_empty() {
        return None;
    }
    let keywords = localised("Keywords").unwrap_or_default();
    Some(Entry {
        id: String::new(),
        wm_class: values
            .get("StartupWMClass")
            .map(|class| (*class).to_owned()),
        words: plain(&format!("{name};{keywords}")),
        folder: folder(
            &exec[0],
            values.get("Categories").copied().unwrap_or_default(),
        ),
        name,
        exec,
        icon: values.get("Icon").map(|icon| (*icon).to_owned()),
    })
}

/// Where data files live, the person's own first.
pub fn data_dirs(variable: impl Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let set = |name: &str| variable(name).filter(|value| !value.is_empty());
    let own = set("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| set("HOME").map(|home| Path::new(&home).join(".local/share")));
    let system = set("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
    own.into_iter()
        .chain(
            system
                .split(':')
                .filter(|dir| !dir.is_empty())
                .map(PathBuf::from),
        )
        .collect()
}

const VINILO: &str = "dev.danielmiguelt.Vinilo";

/// A previous icon sync could pin the system's Colloid or hicolor file
/// before the user's first native login. Resolve only that app's known paths
/// by name so changing themes works even before the next sync.
fn vinilo_packaged(icon: &str) -> bool {
    if icon == "vinilo" {
        return true;
    }
    let Some(path) = icon
        .strip_prefix("/usr/share/icons/")
        .or_else(|| icon.strip_prefix("/usr/local/share/icons/"))
    else {
        return false;
    };
    let Some((folder, file)) = path.rsplit_once('/') else {
        return false;
    };
    let Some(stem) = file
        .strip_suffix(".svg")
        .or_else(|| file.strip_suffix(".png"))
    else {
        return false;
    };
    matches!(stem, VINILO | "vinilo")
        && (matches!(
            folder.strip_suffix("/apps/scalable"),
            Some(
                "Nodalix-Icons"
                    | "Nodalix-Icons-Flat"
                    | "Colloid"
                    | "Colloid-Teal"
                    | "Colloid-Teal-Dark"
                    | "Colloid-Teal-Light"
            )
        ) || matches!(
            folder
                .strip_prefix("hicolor/")
                .and_then(|path| path.strip_suffix("/apps")),
            Some(
                "scalable"
                    | "16x16"
                    | "32x32"
                    | "48x48"
                    | "64x64"
                    | "128x128"
                    | "256x256"
                    | "512x512"
            )
        ))
}

/// Every application, by name. A file earlier in `dirs` hides a later one of the same name,
/// also when what it says is not to show it.
pub fn scan(dirs: &[PathBuf], language: &str) -> Vec<Entry> {
    scan_with(dirs, language, |app, _| app)
}

/// Attach data from the same desktop file that won XDG precedence.
pub fn scan_with<T>(dirs: &[PathBuf], language: &str, map: impl Fn(Entry, &str) -> T) -> Vec<T> {
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    for dir in dirs {
        let Ok(files) = std::fs::read_dir(dir.join("applications")) else {
            continue;
        };
        for file in files.flatten() {
            let path = file.path();
            if path.extension().is_none_or(|e| e != "desktop") || !seen.insert(file.file_name()) {
                continue;
            }
            if let Ok(text) = std::fs::read_to_string(&path)
                && let Some(mut entry) = parse(&text, language)
            {
                if let Some(id) = path.file_stem().and_then(|stem| stem.to_str()) {
                    id.clone_into(&mut entry.id);
                    if matches!(id, VINILO | "vinilo")
                        && entry.icon.as_deref().is_some_and(vinilo_packaged)
                    {
                        entry.icon = Some(VINILO.to_owned());
                    }
                }
                found.push((plain(&entry.name), map(entry, &text)));
            }
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found.into_iter().map(|(_, item)| item).collect()
}

/// Prepare a query once for a whole catalogue. A phrase outranks words
/// spread over the name or keywords, even when those words are out of order.
pub struct Query {
    phrase: String,
    terms: Vec<String>,
}

impl Query {
    pub fn new(text: &str) -> Self {
        let phrase = plain(text.trim());
        let terms = phrase.split_whitespace().map(str::to_owned).collect();
        Self { phrase, terms }
    }

    /// The candidate is already normalized when its owner indexes it.
    pub fn rank(&self, candidate: &str) -> Option<u8> {
        if candidate.contains(&self.phrase) {
            Some(u8::from(!candidate.starts_with(&self.phrase)))
        } else if self.terms.len() > 1 && self.terms.iter().all(|word| candidate.contains(word)) {
            Some(2)
        } else {
            None
        }
    }
}

/// The positions of the applications that match, those whose name starts so first.
pub fn matching(apps: &[Entry], query: &str) -> Vec<usize> {
    if query.trim().is_empty() {
        return (0..apps.len()).collect();
    }
    let query = Query::new(query);
    let mut prefix = Vec::new();
    let mut phrase = Vec::new();
    let mut terms = Vec::new();
    for (i, app) in apps.iter().enumerate() {
        match query.rank(&app.words) {
            Some(0) => prefix.push(i),
            Some(1) => phrase.push(i),
            Some(_) => terms.push(i),
            None => {}
        }
    }
    prefix.extend(phrase);
    prefix.extend(terms);
    prefix
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTES: &str = "[Desktop Entry]\nType=Application\nName=Notes\nName[es]=Notas\n\
        Keywords[es]=apuntes;libreta;\nExec=nodalix-notes %U\nIcon=os.nodalix.Notas\n\
        [Desktop Action new]\nName=New note\nExec=nodalix-notes --new\n";

    #[test]
    fn word_order_and_combining_marks_work_across_keywords() {
        let notes = parse(NOTES, "es").unwrap();
        assert_eq!(matching(&[notes], "libreta  notas"), [0]);
        assert_eq!(
            plain("A\u{301}lbum de disen\u{303}o"),
            plain("Álbum de diseño")
        );
        let query = Query::new("ángulo de ataque");
        assert_eq!(query.rank("angulo de ataque"), Some(0));
        assert_eq!(query.rank("mi angulo de ataque"), Some(1));
        assert_eq!(query.rank("ataque - tabla de angulos"), Some(2));
        assert_eq!(query.rank("tabla de angulos"), None);
    }

    #[test]
    fn folders_are_stable_across_locales_and_category_order() {
        assert_eq!(folder("/usr/bin/nodalix-notes", "Utility;"), "Organización");
        assert_eq!(folder("a", "Utility;Development;"), "Desarrollo");
        assert_eq!(folder("b", "Development;Utility;"), "Desarrollo");
        assert_eq!(folder("c", "NotAGame;"), "Otras");
        assert_eq!(folder("d", ""), "Otras");
        assert_eq!(parse(NOTES, "en").unwrap().folder, "Organización");
    }

    #[test]
    fn an_application_is_read_in_the_persons_language() {
        let entry = parse(NOTES, "es_ES.UTF-8").expect("an application");
        assert_eq!(entry.name, "Notas");
        assert_eq!(entry.exec, ["nodalix-notes"]);
        assert_eq!(entry.icon.as_deref(), Some("os.nodalix.Notas"));
        assert_eq!(parse(NOTES, "en_GB").map(|e| e.name), Some("Notes".into()));
    }

    #[test]
    fn vinilo_uses_the_theme_before_sync_but_keeps_personal_icons() {
        let root = std::env::temp_dir().join(format!("nodalix-vinilo-{}", std::process::id()));
        let folder = root.join("applications");
        std::fs::create_dir_all(&folder).unwrap();
        let stale = "/usr/share/icons/Nodalix-Icons/apps/scalable/dev.danielmiguelt.Vinilo.svg";
        let personal = "/home/user/art/dev.danielmiguelt.Vinilo.svg";
        for (id, icon, expected) in [
            (VINILO, stale, VINILO),
            (
                VINILO,
                "/usr/share/icons/Colloid-Teal/apps/scalable/vinilo.svg",
                VINILO,
            ),
            (
                VINILO,
                "/usr/share/icons/hicolor/512x512/apps/dev.danielmiguelt.Vinilo.png",
                VINILO,
            ),
            ("vinilo", "vinilo", VINILO),
            (VINILO, personal, personal),
            (VINILO, "my-record", "my-record"),
            ("other", stale, stale),
        ] {
            let path = folder.join(format!("{id}.desktop"));
            let text = format!(
                "[Desktop Entry]\nType=Application\nName=Vinilo\nExec=vinilo %U\nIcon={icon}\n"
            );
            std::fs::write(&path, text).unwrap();
            let entries = scan(std::slice::from_ref(&root), "es");
            assert_eq!(entries[0].icon.as_deref(), Some(expected));
            std::fs::remove_file(path).unwrap();
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_application_knows_what_its_windows_call_themselves() {
        let root = std::env::temp_dir().join(format!("nodalix-names-{}", std::process::id()));
        std::fs::create_dir_all(root.join("applications")).expect("a folder");
        let text = format!("{NOTES}[Desktop Entry]\nStartupWMClass=NotesX\n");
        std::fs::write(root.join("applications/os.nodalix.Notas.desktop"), text).expect("a file");
        let found = scan(std::slice::from_ref(&root), "es");
        assert_eq!(found[0].id, "os.nodalix.Notas");
        assert_eq!(found[0].wm_class.as_deref(), Some("NotesX"));
        std::fs::remove_dir_all(root).expect("cleaned up");
    }

    #[test]
    fn what_is_hidden_or_belongs_elsewhere_is_left_out() {
        let with = |line: &str| parse(&format!("[Desktop Entry]\n{line}\n{NOTES_BODY}"), "es");
        const NOTES_BODY: &str = "Type=Application\nName=X\nExec=x";
        assert!(with("").is_some());
        assert!(with("NoDisplay=true").is_none());
        assert!(with("Terminal=true").is_none());
        assert!(with("OnlyShowIn=KDE;").is_none());
        assert!(with("OnlyShowIn=GNOME;").is_some());
        assert!(with("NotShowIn=Nodalix;").is_none());
    }

    #[test]
    fn the_command_is_split_as_the_specification_says() {
        assert_eq!(
            arguments("env A=1 app --x %f"),
            ["env", "A=1", "app", "--x"]
        );
        assert_eq!(
            arguments(r#"sh -c "echo \"hola mundo\"" 100%%"#),
            ["sh", "-c", r#"echo "hola mundo""#, "100%"]
        );
        assert_eq!(arguments(r#"app """#), ["app", ""]);
    }

    #[test]
    fn the_search_forgives_accents_and_puts_beginnings_first() {
        let app = |name: &str| Entry {
            id: name.into(),
            wm_class: None,
            name: name.into(),
            exec: vec!["x".into()],
            icon: None,
            words: plain(name),
            folder: "Otras",
        };
        let apps = [app("Álbum de notas"), app("Notas"), app("Terminal")];
        assert_eq!(matching(&apps, "nota"), [1, 0]);
        assert_eq!(matching(&apps, "album"), [0]);
        assert_eq!(matching(&apps, ""), [0, 1, 2]);
        assert!(matching(&apps, "zzz").is_empty());
    }

    #[test]
    fn the_persons_own_files_hide_the_systems() {
        let root = std::env::temp_dir().join(format!("nodalix-launcher-{}", std::process::id()));
        let (own, system) = (root.join("own"), root.join("system"));
        for dir in [&own, &system] {
            std::fs::create_dir_all(dir.join("applications")).expect("a folder");
        }
        std::fs::write(system.join("applications/notes.desktop"), NOTES).expect("a file");
        let hidden = "[Desktop Entry]\nType=Application\nName=Notes\nExec=x\nHidden=true\n";
        std::fs::write(own.join("applications/notes.desktop"), hidden).expect("a file");
        assert_eq!(scan(std::slice::from_ref(&system), "es").len(), 1);
        assert!(scan(&[own, system], "es").is_empty());
        std::fs::remove_dir_all(root).expect("cleaned up");
    }
}
