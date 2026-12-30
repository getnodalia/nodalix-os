//! Icon and cursor themes found in the icon folders: a folder with an `index.theme` is a theme;
//! it is an icon theme when the index lists directories and a cursor theme when it has a
//! `cursors` folder.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theme {
    /// The folder name, which is what GSettings stores.
    pub id: String,
    /// The theme's own name, for the list.
    pub name: String,
    pub icons: bool,
    pub cursors: bool,
}

/// The theme the system comes with. The other drawings of its applications are themes whose
/// folder adds a word to this name.
const SYSTEM: &str = "Nodalix-Icons";

/// A theme from its folder name, its `index.theme` text and whether it has a `cursors` folder.
/// `languages` are the ones the person reads, the preferred first, as in `Name[es]`.
/// `None` for a hidden theme (`Hidden=true`) or one that is neither kind.
pub fn classify(id: &str, index: &str, has_cursors_dir: bool, languages: &[&str]) -> Option<Theme> {
    let mut name = None;
    // The name in a language and how early that language is in the list.
    let mut translated: Option<(usize, String)> = None;
    let mut directories = false;
    let mut hidden = false;
    let mut in_main = false;
    for line in index.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            // Only the `[Icon Theme]` group describes the theme itself.
            in_main = line == "[Icon Theme]";
            continue;
        }
        if !in_main {
            continue;
        }
        if let Some(value) = line.strip_prefix("Name=") {
            name.get_or_insert_with(|| value.trim().to_owned());
        } else if let Some((language, value)) = line
            .strip_prefix("Name[")
            .and_then(|rest| rest.split_once("]="))
        {
            let place = languages.iter().position(|l| *l == language);
            if let Some(place) = place {
                if translated.as_ref().is_none_or(|(best, _)| place < *best) {
                    translated = Some((place, value.trim().to_owned()));
                }
            }
        } else if let Some(value) = line.strip_prefix("Directories=") {
            directories = !value.trim().is_empty();
        } else if line.eq_ignore_ascii_case("Hidden=true") {
            hidden = true;
        }
    }
    if hidden || (!directories && !has_cursors_dir) {
        return None;
    }
    Some(Theme {
        id: id.to_owned(),
        name: translated
            .map(|(_, name)| name)
            .filter(|n| !n.is_empty())
            .or(name)
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| id.to_owned()),
        icons: directories,
        cursors: has_cursors_dir,
    })
}

/// The drawings the system's own applications can have, the one it comes with first.
pub fn styles(themes: &[Theme]) -> Vec<Theme> {
    let mut styles: Vec<Theme> = themes
        .iter()
        .filter(|t| {
            t.icons
                && t.id
                    .strip_prefix(SYSTEM)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
        })
        .cloned()
        .collect();
    // Stable sort keeps user themes ahead of identically named system copies.
    styles.sort_by(|a, b| a.id.cmp(&b.id));
    styles.dedup_by(|a, b| a.id == b.id);
    styles
}

/// Themes of one kind, by name, without repeats (the first folder with an id wins, so a theme in
/// the user's folder hides the system one).
pub fn sorted(mut themes: Vec<Theme>, cursors: bool) -> Vec<Theme> {
    themes.retain(|t| if cursors { t.cursors } else { t.icons });
    let mut seen = std::collections::HashSet::new();
    themes.retain(|t| seen.insert(t.id.clone()));
    themes.sort_by_key(|t| t.name.to_lowercase());
    themes
}

#[cfg(test)]
mod tests {
    use super::*;

    const ICONS: &str = "[Icon Theme]\nName=Colloid Teal\nDirectories=scalable/apps,16x16/apps\n\n[scalable/apps]\nSize=64\n";

    #[test]
    fn an_icon_theme_is_recognised_by_its_directories() {
        let t = classify("Colloid-Teal", ICONS, false, &[]).unwrap();
        assert!(t.icons && !t.cursors);
        assert_eq!(t.name, "Colloid Teal");
    }

    #[test]
    fn a_cursor_theme_is_recognised_by_its_folder() {
        let t = classify("Bibata", "[Icon Theme]\nName=Bibata\n", true, &[]).unwrap();
        assert!(t.cursors && !t.icons);
    }

    #[test]
    fn hidden_and_empty_themes_are_skipped() {
        assert!(classify(
            "x",
            "[Icon Theme]\nHidden=true\nDirectories=a\n",
            false,
            &[]
        )
        .is_none());
        assert!(classify("x", "[Icon Theme]\nName=Empty\n", false, &[]).is_none());
    }

    #[test]
    fn a_name_in_another_group_is_not_the_themes() {
        let index = "[Icon Theme]\nDirectories=a\n[a]\nName=Wrong\n";
        assert_eq!(
            classify("folder", index, false, &[]).unwrap().name,
            "folder"
        );
    }

    #[test]
    fn the_list_has_one_theme_per_id_by_name() {
        let a = classify("b", "[Icon Theme]\nName=Beta\nDirectories=a\n", false, &[]).unwrap();
        let b = classify("a", "[Icon Theme]\nName=alpha\nDirectories=a\n", false, &[]).unwrap();
        let again = Theme {
            name: "Other".into(),
            ..a.clone()
        };
        let list = sorted(vec![a, b, again], false);
        assert_eq!(
            list.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            ["a", "b"]
        );
    }

    #[test]
    fn a_theme_is_called_as_the_person_reads_it() {
        let index = "[Icon Theme]\nName=Nodalix Flat\nName[es]=Nodalix Plano\n\
                     Name[es_MX]=Otro\nName[de]=Flach\nDirectories=a\n";
        let name = |languages: &[&str]| classify("x", index, false, languages).unwrap().name;
        assert_eq!(name(&["es_ES", "es", "C"]), "Nodalix Plano");
        assert_eq!(name(&["es_MX", "es", "C"]), "Otro");
        assert_eq!(name(&["fr", "C"]), "Nodalix Flat");
        assert_eq!(name(&[]), "Nodalix Flat");
    }

    #[test]
    fn style_previews_keep_the_first_icon_theme_and_ignore_cursor_only_entries() {
        let local = classify(SYSTEM, ICONS, false, &[]).unwrap();
        let other = Theme {
            name: "System".into(),
            ..local.clone()
        };
        let cursor = classify(
            "Nodalix-Icons-Cursor",
            "[Icon Theme]\nName=Cursor",
            true,
            &[],
        )
        .unwrap();
        assert_eq!(styles(&[local.clone(), cursor, other]), [local]);
    }

    #[test]
    fn the_styles_are_the_systems_theme_and_its_other_drawings() {
        let theme = |id: &str| classify(id, ICONS, false, &[]).unwrap();
        let list = [
            theme("Nodalix-Icons-Flat"),
            theme("Adwaita"),
            theme("Nodalix-IconsCopy"),
            theme("Nodalix-Icons"),
        ];
        let ids: Vec<String> = styles(&list).into_iter().map(|t| t.id).collect();
        assert_eq!(ids, ["Nodalix-Icons", "Nodalix-Icons-Flat"]);
        assert!(styles(&list[1..3]).is_empty());
    }
}
