//! The well-known apps the Store offers from the first moment, before Flathub's catalogue has
//! ever been read: what they are, in which group they go and what the icon theme calls them.

use std::sync::Arc;

use serde_json::Value;

use crate::model::{App, Category, Source};

/// The groups of the page of popular apps, in the order they are shown.
pub const GROUPS: &[&str] = &[
    "chat", "internet", "media", "create", "office", "dev", "games", "tools", "science", "ai",
];

/// Reads the list. Rows without an id or a name are left out.
pub fn read(json: &str, spanish: bool) -> Vec<App> {
    let Ok(Value::Array(rows)) = serde_json::from_str(json) else {
        return Vec::new();
    };
    rows.iter()
        .filter_map(|row| {
            let field = |key: &str| row.get(key).and_then(Value::as_str).unwrap_or("");
            let (id, name) = (field("id"), field("name"));
            if id.is_empty() || name.is_empty() {
                return None;
            }
            let summary = field(if spanish { "summary_es" } else { "summary" });
            Some(App {
                id: format!("flatpak:user:app/{id}/{}/stable", std::env::consts::ARCH),
                app_id: id.to_string(),
                name: name.to_string(),
                summary: summary.to_string(),
                source: Some(Source::Flatpak),
                categories: Category::parse(field("category")).into_iter().collect(),
                group: field("group").to_string(),
                alias: Some(field("icon").to_string()).filter(|a| !a.is_empty()),
                popular: true,
                info: Some(Arc::default()),
                ..App::default()
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::catalog::Catalog;

    const SHIPPED: &str = include_str!("../../../data/popular.json");

    #[test]
    fn every_shipped_row_is_whole() {
        let rows: Vec<Value> = serde_json::from_str(SHIPPED).unwrap();
        let apps = read(SHIPPED, false);
        assert_eq!(apps.len(), rows.len());
        assert!(apps.len() > 200);
        let mut seen = HashSet::new();
        for app in &apps {
            assert!(seen.insert(&app.app_id), "{} twice", app.app_id);
            assert!(GROUPS.contains(&app.group.as_str()), "{}", app.app_id);
            assert_eq!(app.categories.len(), 1, "{}", app.app_id);
            assert!(!app.summary.is_empty(), "{}", app.app_id);
        }
        for app in read(SHIPPED, true) {
            assert!(!app.summary.is_empty(), "{}", app.app_id);
        }
    }

    #[test]
    fn a_listed_app_is_there_before_flathub_and_once_after() {
        let list = r#"[{"id":"org.example.App","name":"App","group":"chat","category":"internet","summary":"Talk","summary_es":"Habla"}]"#;
        let mut catalog = Catalog::default();
        catalog.set_popular(read(list, true));
        let app = catalog.by_app_id("org.example.App").unwrap();
        assert_eq!(app.summary, "Habla");
        assert_eq!(app.source(), Source::Flatpak);
        assert!(app.id.starts_with("flatpak:user:app/org.example.App/"));
        assert_eq!(catalog.popular().len(), 1);

        let component = crate::appstream::Component {
            id: "org.example.App".into(),
            name: "App from Flathub".into(),
            summary: "Theirs".into(),
            bundle: format!("app/org.example.App/{}/stable", std::env::consts::ARCH),
            ..Default::default()
        };
        catalog.set_flathub(vec![component], std::path::PathBuf::new());
        assert_eq!(catalog.popular().len(), 1);
        let app = catalog.popular()[0];
        assert_eq!(app.name, "App from Flathub");
        assert_eq!(app.group, "chat");
        assert!(app.popular);
    }
}
