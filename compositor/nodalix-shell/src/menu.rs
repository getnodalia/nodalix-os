// SPDX-License-Identifier: GPL-3.0-or-later
//! The menus of the bar: what the menu reader says the window's program offers, and what the
//! shell offers for any application.

use serde_json::Value;

use crate::apps::{self, Entry};

/// How far down and how wide a tree is followed: a program's menus are not trusted.
pub const MAX_DEPTH: usize = 8;
pub const MAX_ITEMS: usize = 300;
/// The height of the bar the menus hang from.
pub const BAR_HEIGHT: f32 = 32.0;
/// The room on each side of a title in the bar.
pub const TITLE_PAD: f32 = 10.0;

/// The keys of what the shell itself offers for any application.
pub const NEW_WINDOW: &str = "shell:new";
pub const FULLSCREEN: &str = "shell:fullscreen";
pub const CLOSE: &str = "shell:close";
pub const QUIT: &str = "shell:quit";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mark {
    #[default]
    None,
    Check,
    Radio,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Node {
    pub label: String,
    /// What the reader is told to activate.
    pub key: String,
    pub enabled: bool,
    pub mark: Mark,
    pub separator: bool,
    pub children: Vec<Node>,
}

/// A label without the underline that marks its keyboard letter; two are one that shows.
fn shown(label: &str) -> String {
    let mut text = String::with_capacity(label.len());
    let mut characters = label.chars();
    while let Some(c) = characters.next() {
        match c {
            '_' => text.extend(characters.next()),
            other => text.push(other),
        }
    }
    text
}

fn node(value: &Value, depth: usize) -> Node {
    let text = |name: &str| value.get(name).and_then(Value::as_str).unwrap_or_default();
    let flag = |name: &str| value.get(name).and_then(Value::as_bool);
    if flag("separator") == Some(true) {
        return Node {
            separator: true,
            ..Node::default()
        };
    }
    let on = flag("toggleState") == Some(true);
    Node {
        label: shown(text("label")),
        key: text("key").to_owned(),
        enabled: flag("enabled") != Some(false),
        mark: match text("toggleType") {
            "checkmark" if on => Mark::Check,
            "radio" if on => Mark::Radio,
            _ => Mark::None,
        },
        separator: false,
        children: nodes(value.get("children"), depth + 1),
    }
}

fn nodes(values: Option<&Value>, depth: usize) -> Vec<Node> {
    if depth > MAX_DEPTH {
        return Vec::new();
    }
    values
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .take(MAX_ITEMS)
                .map(|value| node(value, depth))
                .collect()
        })
        .unwrap_or_default()
}

/// What the reader sends: the window it is about and its top menus.
pub fn parse(told: &str) -> Option<(String, Vec<Node>)> {
    let value: Value = serde_json::from_str(told).ok()?;
    let items = value.get("items").filter(|items| items.is_array())?;
    let window = value.get("window").and_then(Value::as_str);
    Some((window.unwrap_or_default().to_owned(), nodes(Some(items), 1)))
}

fn offered(label: impl Into<String>, key: &str) -> Node {
    Node {
        label: label.into(),
        key: key.into(),
        enabled: true,
        ..Node::default()
    }
}

/// The bar's menus: first the one under the application's name, with its own items of that
/// name and what the shell can do with any window, then the rest of the program's.
pub fn bar(app: &str, mut tree: Vec<Node>, can_start: bool) -> Vec<Node> {
    let own = tree
        .iter()
        .position(|menu| menu.label.eq_ignore_ascii_case(app));
    let mut items = own.map_or_else(Vec::new, |at| tree.remove(at).children);
    let separator = || Node {
        separator: true,
        ..Node::default()
    };
    if !items.is_empty() {
        items.push(separator());
    }
    if can_start {
        items.push(offered("Ventana nueva", NEW_WINDOW));
    }
    items.push(offered("Pantalla completa", FULLSCREEN));
    items.push(separator());
    items.push(offered("Cerrar ventana", CLOSE));
    items.push(offered(format!("Salir de {app}"), QUIT));
    let mut menu = offered(app, "");
    menu.children = items;
    tree.insert(0, menu);
    tree
}

/// The value of a property of the window in use.
fn property<'a>(window: &'a [(String, String)], key: &str) -> Option<&'a str> {
    window
        .iter()
        .find(|(known, _)| known == key)
        .map(|(_, value)| value.as_str())
}

/// The bar's menus for the window in use, given what the engine told of it and the tree the
/// reader last sent. Nothing is shown with no window.
pub fn of_window(
    window: &[(String, String)],
    apps: &[Entry],
    tree: &(String, Vec<Node>),
) -> Vec<Node> {
    let Some(id) = property(window, "nodalix_window_id") else {
        return Vec::new();
    };
    let app_id = property(window, "appName").unwrap_or_default();
    let entry = apps::of_window(apps, app_id).map(|at| &apps[at]);
    let name = entry.map_or_else(
        || {
            crate::windows::Window {
                app_id: app_id.to_owned(),
                ..Default::default()
            }
            .name_of_program()
        },
        |app| app.name.clone(),
    );
    // What arrived for another window is not this one's.
    let own = if tree.0 == id {
        tree.1.clone()
    } else {
        Vec::new()
    };
    bar(&name, own, entry.is_some())
}

/// Where each title goes along the bar, as its start and width, given the width of its words.
pub fn titles(start: f32, words: &[f32]) -> Vec<(f32, f32)> {
    let mut left = start;
    words
        .iter()
        .map(|words| {
            let title = (left, words + 2.0 * TITLE_PAD);
            left += title.1;
            title
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(label: &str, key: &str) -> Node {
        Node {
            label: label.into(),
            key: key.into(),
            ..Node::default()
        }
    }

    #[test]
    fn a_tree_is_read_as_the_reader_sends_it() {
        let told = r#"{"window": "gedit:3", "items": [
            {"label": "_Archivo", "key": "Archivo", "enabled": true, "toggleType": "",
             "toggleState": false, "children": [
                {"label": "_Abrir…", "key": "Archivo>Abrir", "enabled": true},
                {"separator": true},
                {"label": "Guardar__como", "key": "g", "enabled": false},
                {"label": "Ajuste de líneas", "key": "w", "enabled": true,
                 "toggleType": "checkmark", "toggleState": true}
             ]}
        ]}"#;
        let (window, items) = parse(told).expect("a tree");
        assert_eq!(window, "gedit:3");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].label, "Archivo");
        let file = &items[0].children;
        assert_eq!(file[0].label, "Abrir…");
        assert_eq!(file[0].key, "Archivo>Abrir");
        assert!(file[0].enabled && file[0].mark == Mark::None);
        assert!(file[1].separator);
        assert_eq!(file[2].label, "Guardar_como");
        assert!(!file[2].enabled);
        assert_eq!(file[3].mark, Mark::Check);
        assert_eq!(parse("not a tree"), None);
        assert_eq!(parse(r#"{"items": 3}"#), None);
    }

    #[test]
    fn a_tree_too_deep_or_too_wide_is_cut() {
        let mut deep = r#"{"label": "x"}"#.to_owned();
        for _ in 0..40 {
            deep = format!(r#"{{"label": "x", "children": [{deep}]}}"#);
        }
        let (_, items) = parse(&format!(r#"{{"items": [{deep}]}}"#)).expect("a tree");
        let mut depth = 0;
        let mut node = items.first();
        while let Some(at) = node {
            depth += 1;
            node = at.children.first();
        }
        assert_eq!(depth, MAX_DEPTH);
        let wide = vec![r#"{"label": "x"}"#; MAX_ITEMS + 50].join(",");
        let (_, items) = parse(&format!(r#"{{"items": [{wide}]}}"#)).expect("a tree");
        assert_eq!(items.len(), MAX_ITEMS);
    }

    #[test]
    fn the_menu_named_after_the_application_joins_its_own() {
        let mut own = entry("Vinilo", "v");
        own.children = vec![entry("Acerca de", "about")];
        let tree = vec![own, entry("Archivo", "a")];
        let bar = bar("Vinilo", tree, true);
        assert_eq!(
            bar.iter()
                .map(|menu| menu.label.as_str())
                .collect::<Vec<_>>(),
            ["Vinilo", "Archivo"]
        );
        let keys: Vec<_> = bar[0]
            .children
            .iter()
            .filter(|item| !item.separator)
            .map(|item| item.key.as_str())
            .collect();
        assert_eq!(
            keys,
            [
                "about",
                "shell:new",
                "shell:fullscreen",
                "shell:close",
                "shell:quit"
            ]
        );
    }

    #[test]
    fn every_application_gets_a_menu_of_its_own() {
        // One that exports nothing, and that nothing can start again.
        let bar = bar("Calculadora", Vec::new(), false);
        assert_eq!(bar.len(), 1);
        assert_eq!(bar[0].label, "Calculadora");
        let keys: Vec<_> = bar[0]
            .children
            .iter()
            .filter(|item| !item.separator)
            .map(|item| item.key.as_str())
            .collect();
        assert_eq!(keys, ["shell:fullscreen", "shell:close", "shell:quit"]);
    }

    #[test]
    fn menus_are_those_of_the_window_in_use() {
        let apps = [apps::parse(
            "[Desktop Entry]\nType=Application\nName=Editor de texto\nExec=gedit\n",
            "es",
        )
        .map(|mut app| {
            app.id = "org.gnome.gedit".into();
            app
        })
        .expect("an application")];
        let window: Vec<(String, String)> = [
            ("nodalix_window_id", "org.gnome.gedit:4"),
            ("appName", "org.gnome.gedit"),
        ]
        .map(|(key, value)| (key.into(), value.into()))
        .into();
        let titles = |tree: &(String, Vec<Node>)| -> Vec<String> {
            of_window(&window, &apps, tree)
                .into_iter()
                .map(|menu| menu.label)
                .collect()
        };
        let tree = |id: &str| (id.to_owned(), vec![entry("Archivo", "a")]);
        assert_eq!(
            titles(&tree("org.gnome.gedit:4")),
            ["Editor de texto", "Archivo"]
        );
        // What arrived for another window is left out.
        assert_eq!(titles(&tree("other:1")), ["Editor de texto"]);
        assert!(of_window(&[], &apps, &tree("")).is_empty());
    }

    #[test]
    fn titles_follow_each_other_along_the_bar() {
        assert_eq!(
            titles(100.0, &[40.0, 20.0]),
            [
                (100.0, 40.0 + 2.0 * TITLE_PAD),
                (140.0 + 2.0 * TITLE_PAD, 20.0 + 2.0 * TITLE_PAD)
            ]
        );
    }
}
