// SPDX-License-Identifier: GPL-3.0-or-later
//! Ephemeral search index. Only compositor-issued lifetime tokens can be
//! activated. A desktop entry supplies artwork and a name, never a command.

use super::{Entry, Hit, apps};
use nodalix_shell::windows::Window;
use std::{cmp::Reverse, collections::HashMap};

#[derive(Default)]
pub(super) struct Index {
    revision: u64,
    pub available: bool,
    pub changed: bool,
    aliases: HashMap<String, usize>,
    rows: HashMap<u64, Row>,
}

pub(super) struct Row {
    seen: u64,
    pub title: String,
    pub app: Option<usize>,
    pub subtitle: Option<String>,
    pub active: bool,
    pub minimized: bool,
    app_id: String,
    key: String,
    used: u64,
}

// Keep a client's title on its own line and out of the system status label.
fn label(value: &str) -> String {
    value
        .trim()
        .chars()
        .take(512)
        .map(|c| match c {
            '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect::<String>()
        .trim()
        .to_owned()
}

impl Row {
    fn new(window: &Window, apps: &[Entry], aliases: &HashMap<String, usize>) -> Self {
        let app_id = label(&window.app_id);
        let app = aliases.get(&app_id.to_ascii_lowercase()).copied();
        let program = app
            .map(|i| apps[i].name.as_str())
            .unwrap_or_else(|| app_id.rsplit('.').next().unwrap_or_default());
        let mut title = label(window.display_name());
        if title.is_empty() {
            title = if program.is_empty() {
                "Ventana"
            } else {
                program
            }
            .to_owned();
        }
        let key = apps::plain(&format!("{title} {program} {app_id}"));
        let subtitle = (!program.is_empty() && !title.eq_ignore_ascii_case(program))
            .then(|| program.to_owned());
        Self {
            title,
            app,
            subtitle,
            app_id,
            key,
            seen: 0,
            active: false,
            minimized: false,
            used: 0,
        }
    }
}

impl Index {
    pub fn update<'a>(
        &mut self,
        revision: u64,
        available: bool,
        windows: impl Iterator<Item = (u64, &'a Window, bool)>,
        apps: &[Entry],
    ) {
        if self.revision == revision {
            return;
        }
        self.revision = revision;
        self.available = available;
        self.changed = true;
        if !available {
            self.rows.clear();
            return;
        }
        // Prefer desktop ids, then StartupWMClass and finally short ids.
        if self.aliases.is_empty() {
            for (i, app) in apps.iter().enumerate() {
                if !app.id.is_empty() {
                    self.aliases.entry(app.id.to_ascii_lowercase()).or_insert(i);
                }
            }
            for (i, app) in apps.iter().enumerate() {
                if let Some(class) = &app.wm_class
                    && !class.is_empty()
                {
                    self.aliases.entry(class.to_ascii_lowercase()).or_insert(i);
                }
            }
            for (i, app) in apps.iter().enumerate() {
                if let Some((_, short)) = app.id.rsplit_once('.')
                    && !short.is_empty()
                {
                    self.aliases.entry(short.to_ascii_lowercase()).or_insert(i);
                }
            }
        }
        for (token, window, minimized) in windows {
            let build = || Row::new(window, apps, &self.aliases);
            let row = self
                .rows
                .entry(token)
                .and_modify(|row| {
                    if row.title != window.display_name() || row.app_id != window.app_id {
                        *row = build();
                    }
                })
                .or_insert_with(build);
            row.seen = revision;
            row.active = window.active;
            row.used = window.used;
            row.minimized = minimized;
        }
        self.rows.retain(|_, row| row.seen == revision);
    }

    pub fn get(&self, token: u64) -> Option<&Row> {
        self.rows.get(&token)
    }

    pub fn matching(&self, text: &str) -> Vec<Hit> {
        let query = apps::Query::new(text);
        let mut results: Vec<_> = self
            .rows
            .iter()
            .filter_map(|(&token, row)| {
                let rank = query.rank(&row.key)?;
                Some((rank, row.active, row.minimized, Reverse(row.used), token))
            })
            .collect();
        results.sort_unstable();
        results
            .into_iter()
            .map(|(.., token)| Hit::Window(token))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_titles_and_class_aliases_never_inject_control_characters() {
        let app = apps::parse(
            "[Desktop Entry]\nType=Application\nName=Edición\nExec=editor\nStartupWMClass=MyEditor",
            "es",
        )
        .unwrap();
        let data = [
            Window {
                title: "\u{202e}Nivel\nUno\u{2066}".into(),
                app_id: "myeditor".into(),
                ..Default::default()
            },
            Window {
                app_id: "org.example.Archivos".into(),
                ..Default::default()
            },
            Window::default(),
        ];
        let mut index = Index::default();
        index.update(
            1,
            true,
            data.iter().enumerate().map(|(i, w)| (i as u64, w, false)),
            &[app],
        );
        let row = index.get(0).unwrap();
        assert_eq!(row.title, "Nivel Uno");
        assert_eq!(row.subtitle.as_deref(), Some("Edición"));
        assert_eq!(index.matching("edicion nivel"), [Hit::Window(0)]);
        assert_eq!(index.get(1).unwrap().title, "Archivos");
        assert_eq!(index.get(2).unwrap().title, "Ventana");
        assert_eq!(label(&"É".repeat(513)).chars().count(), 512);
    }

    #[test]
    fn unchanged_revision_does_no_index_work_and_keeps_distinct_windows() {
        let window = Window {
            title: "Borrador".into(),
            ..Default::default()
        };
        let mut index = Index::default();
        index.update(
            1,
            true,
            [(4, &window, false), (7, &window, false)].into_iter(),
            &[],
        );
        index.changed = false;
        index.update(
            1,
            true,
            std::iter::from_fn(|| panic!("unexpected rescan")),
            &[],
        );
        assert!(!index.changed);
        assert_eq!(index.matching("borrador"), [Hit::Window(4), Hit::Window(7)]);
    }
}
