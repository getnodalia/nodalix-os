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
    /// The name and the keywords, ready to be searched.
    words: String,
}

/// Lower case without accents, so that typing is forgiving.
pub fn plain(text: &str) -> String {
    text.to_lowercase()
        .chars()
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

/// The language the names are wanted in.
pub fn language() -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
        .unwrap_or_default()
}

/// Every application, by name. A file earlier in `dirs` hides a later one of the same name,
/// also when what it says is not to show it.
pub fn scan(dirs: &[PathBuf], language: &str) -> Vec<Entry> {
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
                }
                found.push(entry);
            }
        }
    }
    found.sort_by_cached_key(|entry| plain(&entry.name));
    found
}

/// The application a window belongs to: by its desktop id, its window class, or the last part
/// of a reverse-domain id, without telling capitals apart.
pub fn of_window(apps: &[Entry], app_id: &str) -> Option<usize> {
    if app_id.is_empty() {
        return None;
    }
    let same = |other: &str| other.eq_ignore_ascii_case(app_id);
    apps.iter()
        .position(|app| app.id == app_id)
        .or_else(|| apps.iter().position(|app| same(&app.id)))
        .or_else(|| {
            apps.iter()
                .position(|app| app.wm_class.as_deref().is_some_and(same))
        })
        .or_else(|| {
            apps.iter()
                .position(|app| app.id.rsplit('.').next().is_some_and(same))
        })
}

/// The icon of the application one of these names, tried in turn: by its file or by its name.
pub fn icon_of<'a>(apps: &'a [Entry], names: &[&str]) -> Option<&'a str> {
    names
        .iter()
        .filter(|name| !name.is_empty())
        .find_map(|name| {
            let name = plain(name);
            apps.iter()
                .find(|app| plain(&app.id) == name || plain(&app.name) == name)
                .and_then(|app| app.icon.as_deref())
        })
}

/// The positions of the applications that match, those whose name starts so first.
pub fn matching(apps: &[Entry], query: &str) -> Vec<usize> {
    let query = plain(query.trim());
    let mut found: Vec<usize> = (0..apps.len())
        .filter(|&i| apps[i].words.contains(&query))
        .collect();
    found.sort_by_key(|&i| !plain(&apps[i].name).starts_with(&query));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTES: &str = "[Desktop Entry]\nType=Application\nName=Notes\nName[es]=Notas\n\
        Keywords[es]=apuntes;libreta;\nExec=nodalix-notes %U\nIcon=os.nodalix.Notas\n\
        [Desktop Action new]\nName=New note\nExec=nodalix-notes --new\n";

    #[test]
    fn an_application_is_read_in_the_persons_language() {
        let entry = parse(NOTES, "es_ES.UTF-8").expect("an application");
        assert_eq!(entry.name, "Notas");
        assert_eq!(entry.exec, ["nodalix-notes"]);
        assert_eq!(entry.icon.as_deref(), Some("os.nodalix.Notas"));
        assert_eq!(parse(NOTES, "en_GB").map(|e| e.name), Some("Notes".into()));
    }

    #[test]
    fn a_program_is_known_by_its_file_or_by_its_name() {
        let mut notes = parse(NOTES, "es").expect("an application");
        notes.id = "os.nodalix.Notas".to_owned();
        let apps = [notes];
        for name in ["os.nodalix.Notas", "notas", "NOTAS"] {
            assert_eq!(icon_of(&apps, &["", name]), Some("os.nodalix.Notas"));
        }
        assert_eq!(icon_of(&apps, &["Correo"]), None);
        assert_eq!(icon_of(&apps, &[""]), None);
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
