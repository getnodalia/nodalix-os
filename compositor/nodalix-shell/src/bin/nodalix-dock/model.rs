// SPDX-License-Identifier: GPL-3.0-or-later
//! What the dock holds: the pinned applications and the ones with a window open, and what a
//! press on each of them does.

use nodalix_shell::{apps::Entry, windows::Window};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// The position of the application in the list, if it is one that is known.
    pub entry: Option<usize>,
    /// Its desktop id, or what its windows call themselves.
    pub id: String,
    pub name: String,
    pub pinned: bool,
    pub windows: Vec<u32>,
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Start the application at this position of the list.
    Launch(usize),
    /// Bring this window forward.
    Activate(u32),
    Nothing,
}

/// The desktop ids in a `gsettings` list such as `['a.desktop', 'b.desktop']`.
pub fn pinned(answer: &str) -> Vec<String> {
    answer
        .split('\'')
        .skip(1)
        .step_by(2)
        .map(|file| file.trim_end_matches(".desktop").to_owned())
        .collect()
}

/// The application a window belongs to: by its desktop id, its window class, or the last part
/// of a reverse-domain id, without telling capitals apart.
fn owner(app_id: &str, apps: &[Entry]) -> Option<usize> {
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

/// The pins after the person pins or unpins an application.
pub fn toggled(pins: &[String], id: &str) -> Vec<String> {
    let mut after: Vec<String> = pins.iter().filter(|pin| *pin != id).cloned().collect();
    if after.len() == pins.len() {
        after.push(id.to_owned());
    }
    after
}

/// The pins after `id` is put before the pin `before`, or last.
pub fn moved(pins: &[String], id: &str, before: Option<&str>) -> Vec<String> {
    let mut after: Vec<String> = pins.iter().filter(|pin| *pin != id).cloned().collect();
    let at = before
        .and_then(|before| after.iter().position(|pin| pin == before))
        .unwrap_or(after.len());
    after.insert(at, id.to_owned());
    after
}

/// The list as `gsettings` reads it.
pub fn written(pins: &[String]) -> String {
    let files: Vec<String> = pins
        .iter()
        .filter(|id| !id.contains(['\'', '\\']))
        .map(|id| format!("'{id}.desktop'"))
        .collect();
    if files.is_empty() {
        "@as []".to_owned()
    } else {
        format!("[{}]", files.join(", "))
    }
}

/// The pinned applications in their order, then the rest that have a window open.
pub fn items(pinned: &[String], apps: &[Entry], windows: &[Window]) -> Vec<Item> {
    let mut items: Vec<Item> = Vec::new();
    for id in pinned {
        let entry = apps.iter().position(|app| app.id == *id);
        if let Some(position) = entry
            && !items.iter().any(|item| item.entry == entry)
        {
            items.push(Item {
                entry,
                id: id.clone(),
                name: apps[position].name.clone(),
                pinned: true,
                windows: Vec::new(),
                active: false,
            });
        }
    }
    for window in windows {
        let entry = owner(&window.app_id, apps);
        let known = items.iter().position(|item| match entry {
            Some(_) => item.entry == entry,
            None => item.entry.is_none() && item.id == window.app_id,
        });
        let position = known.unwrap_or_else(|| {
            let app = entry.map(|position| &apps[position]);
            items.push(Item {
                entry,
                id: app.map_or_else(|| window.app_id.clone(), |app| app.id.clone()),
                // Without an application the window's program names it.
                name: app.map_or_else(
                    || {
                        Window {
                            app_id: window.app_id.clone(),
                            ..Window::default()
                        }
                        .name()
                    },
                    |app| app.name.clone(),
                ),
                pinned: false,
                windows: Vec::new(),
                active: false,
            });
            items.len() - 1
        });
        items[position].windows.push(window.id);
        items[position].active |= window.active;
    }
    items
}

pub fn press(item: &Item, windows: &[Window]) -> Action {
    let own: Vec<&Window> = item
        .windows
        .iter()
        .filter_map(|id| windows.iter().find(|window| window.id == *id))
        .collect();
    let next = match own.iter().position(|window| window.active) {
        Some(active) => own.get((active + 1) % own.len()),
        None => own.iter().max_by_key(|window| window.used),
    };
    match (next, item.entry) {
        (Some(window), _) => Action::Activate(window.id),
        (None, Some(entry)) => Action::Launch(entry),
        (None, None) => Action::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, class: Option<&str>) -> Entry {
        let text = format!(
            "[Desktop Entry]\nType=Application\nName={id}\nExec={id}\n{}",
            class.map_or(String::new(), |c| format!("StartupWMClass={c}\n"))
        );
        let mut entry = nodalix_shell::apps::parse(&text, "es").expect("an application");
        entry.id = id.into();
        entry
    }

    fn window(id: u32, app_id: &str, active: bool, used: u64) -> Window {
        Window {
            id,
            title: format!("Ventana {id}"),
            app_id: app_id.into(),
            active,
            used,
        }
    }

    #[test]
    fn a_pin_can_be_put_before_another_or_last() {
        let pins: Vec<String> = ["a", "gone", "b"].map(String::from).into();
        let after = |id, before| moved(&pins, id, before).join(" ");
        assert_eq!(after("a", None), "gone b a");
        assert_eq!(after("b", Some("a")), "b a gone");
        assert_eq!(after("new", Some("b")), "a gone new b");
        assert_eq!(after("new", Some("nothing")), "a gone b new");
    }

    #[test]
    fn the_pinned_list_is_read_as_gsettings_writes_it() {
        assert_eq!(
            pinned("['org.gnome.Nautilus.desktop', 'brujula.desktop']\n"),
            ["org.gnome.Nautilus", "brujula"]
        );
        assert!(pinned("@as []").is_empty());
        assert!(pinned("").is_empty());
    }

    #[test]
    fn pinning_adds_at_the_end_and_unpinning_takes_out() {
        let pins = ["a".to_owned(), "gone".to_owned()];
        assert_eq!(toggled(&pins, "b"), ["a", "gone", "b"]);
        assert_eq!(toggled(&pins, "a"), ["gone"]);
        assert_eq!(written(&pins), "['a.desktop', 'gone.desktop']");
        assert_eq!(written(&[]), "@as []");
        assert_eq!(pinned(&written(&pins)), pins);
        // A name that would break out of the quotes is not written.
        assert_eq!(written(&["x'y".to_owned()]), "@as []");
    }

    #[test]
    fn pinned_applications_come_first_and_open_ones_follow() {
        let apps = [
            app("os.nodalix.Notas", None),
            app("brujula", None),
            app("foot", None),
        ];
        let pins = ["brujula".to_owned(), "missing".to_owned()];
        let windows = [
            window(1, "os.nodalix.Notas", false, 0),
            window(2, "brujula", true, 1),
        ];
        let found = items(&pins, &apps, &windows);
        let ids: Vec<&str> = found.iter().map(|i| i.id.as_str()).collect();
        // A pin whose application is not installed takes no room.
        assert_eq!(ids, ["brujula", "os.nodalix.Notas"]);
        assert!(found[0].pinned && found[0].active);
        assert_eq!(found[0].windows, [2]);
        assert!(!found[1].pinned && !found[1].active);
    }

    #[test]
    fn a_window_finds_its_application_by_any_of_its_names() {
        let apps = [
            app("org.gnome.Nautilus", None),
            app("visual-studio-code", Some("Code")),
        ];
        let windows = [
            window(1, "nautilus", false, 0),
            window(2, "code", false, 0),
            window(3, "Org.Gnome.Nautilus", false, 0),
            window(4, "unknown.Thing", false, 0),
        ];
        let found = items(&[], &apps, &windows);
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].windows, [1, 3]);
        assert_eq!(
            (found[1].entry, found[1].windows.as_slice()),
            (Some(1), &[2][..])
        );
        // What no application claims still shows, under its own name.
        assert_eq!(
            (found[2].entry, found[2].id.as_str()),
            (None, "unknown.Thing")
        );
        assert_eq!(found[2].name, "Thing");
    }

    #[test]
    fn a_press_starts_brings_forward_or_walks_the_windows() {
        let apps = [app("foot", None)];
        let pins = ["foot".to_owned()];
        let none = items(&pins, &apps, &[]);
        assert_eq!(press(&none[0], &[]), Action::Launch(0));

        // Not active: the window used last.
        let behind = [window(1, "foot", false, 7), window(2, "foot", false, 3)];
        let item = &items(&pins, &apps, &behind)[0];
        assert_eq!(press(item, &behind), Action::Activate(1));

        // Active: the next one, round to the first.
        let front = [window(1, "foot", false, 7), window(2, "foot", true, 8)];
        let item = &items(&pins, &apps, &front)[0];
        assert_eq!(press(item, &front), Action::Activate(1));

        // An unknown one with no windows cannot be started.
        let lost = Item {
            entry: None,
            id: "x".into(),
            name: "x".into(),
            pinned: false,
            windows: Vec::new(),
            active: false,
        };
        assert_eq!(press(&lost, &[]), Action::Nothing);
    }
}
