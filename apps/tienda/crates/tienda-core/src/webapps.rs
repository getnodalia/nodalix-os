//! Sites as apps, through Brújula: the same list and launchers Brújula keeps, so that an app
//! added here shows in Brújula's preferences and the other way round. Brújula reads its list
//! from disk each time, and writes the icon of the site into the launcher when it first opens.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::model::{App, Category, Icon, Source};

/// A site offered ready to add.
pub struct Offer {
    pub id: &'static str,
    pub name: &'static str,
    pub url: &'static str,
    pub summary: &'static str,
    pub category: Category,
}

/// Popular services that have no app of their own for Linux.
pub const OFFERS: &[Offer] = &[
    Offer {
        id: "whatsapp",
        name: "WhatsApp",
        url: "https://web.whatsapp.com/",
        summary: "Messages and calls on WhatsApp.",
        category: Category::Internet,
    },
    Offer {
        id: "gemini",
        name: "Gemini",
        url: "https://gemini.google.com/",
        summary: "Google's assistant.",
        category: Category::Utility,
    },
    Offer {
        id: "copilot",
        name: "Copilot",
        url: "https://copilot.microsoft.com/",
        summary: "Microsoft's assistant.",
        category: Category::Utility,
    },
    Offer {
        id: "perplexity",
        name: "Perplexity",
        url: "https://www.perplexity.ai/",
        summary: "Search with answers from AI.",
        category: Category::Utility,
    },
    Offer {
        id: "notion",
        name: "Notion",
        url: "https://www.notion.so/",
        summary: "Notes, documents and projects.",
        category: Category::Office,
    },
    Offer {
        id: "figma",
        name: "Figma",
        url: "https://www.figma.com/",
        summary: "Design interfaces as a team.",
        category: Category::Graphics,
    },
    Offer {
        id: "canva",
        name: "Canva",
        url: "https://www.canva.com/",
        summary: "Simple designs, slides and videos.",
        category: Category::Graphics,
    },
    Offer {
        id: "microsoft365",
        name: "Microsoft 365",
        url: "https://www.office.com/",
        summary: "Word, Excel and PowerPoint on the web.",
        category: Category::Office,
    },
    Offer {
        id: "google-docs",
        name: "Google Docs",
        url: "https://docs.google.com/",
        summary: "Documents from Google.",
        category: Category::Office,
    },
    Offer {
        id: "youtube-music",
        name: "YouTube Music",
        url: "https://music.youtube.com/",
        summary: "Music from YouTube.",
        category: Category::AudioVideo,
    },
];

/// The id NXPM-like ids take for web apps.
pub fn offer_id(offer: &str) -> String {
    format!("web:{offer}")
}

fn list_file(data: &Path) -> PathBuf {
    data.join("brujula").join("webapps.json")
}

fn launcher(data: &Path, id: &str) -> PathBuf {
    data.join("applications")
        .join(format!("brujula-webapp-{id}.desktop"))
}

fn read(data: &Path) -> Value {
    std::fs::read_to_string(list_file(data))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({ "items": [] }))
}

fn write_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let temporary = path.with_extension("tmp");
    std::fs::write(&temporary, text)?;
    std::fs::rename(temporary, path)
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 48
        && !id.starts_with('-')
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// The web apps Brújula has, as (id, name, url).
pub fn installed(data: &Path) -> Vec<(String, String, String)> {
    let list = read(data);
    let Some(items) = list["items"].as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let id = item["id"].as_str()?;
            valid_id(id).then(|| {
                (
                    id.to_string(),
                    item["name"].as_str().unwrap_or(id).to_string(),
                    item["url"].as_str().unwrap_or("").to_string(),
                )
            })
        })
        .collect()
}

/// The store's rows for web apps: the offers, plus the ones the person already has.
pub fn apps(data: &Path) -> Vec<App> {
    let have = installed(data);
    let of_offer = |url: &str| have.iter().find(|(_, _, u)| u == url);
    let mut apps: Vec<App> = OFFERS
        .iter()
        .map(|offer| {
            let mine = of_offer(offer.url);
            App {
                id: offer_id(mine.map_or(offer.id, |(id, _, _)| id)),
                app_id: offer.url.to_string(),
                name: offer.name.to_string(),
                summary: offer.summary.to_string(),
                source: Some(Source::Web),
                installed: mine.is_some(),
                icon: Icon::Suite(format!("web-{}", offer.id)),
                categories: vec![offer.category],
                maker: host(offer.url),
                ..App::default()
            }
        })
        .collect();
    for (id, name, url) in &have {
        if !OFFERS.iter().any(|o| o.url == url) {
            apps.push(App {
                id: offer_id(id),
                app_id: url.clone(),
                name: name.clone(),
                summary: url.clone(),
                source: Some(Source::Web),
                installed: true,
                maker: host(url),
                ..App::default()
            });
        }
    }
    apps
}

fn host(url: &str) -> String {
    url.split("://")
        .nth(1)
        .unwrap_or("")
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .trim_start_matches("www.")
        .to_string()
}

/// A web address the person typed, completed with `https://`.
pub fn address(typed: &str) -> Option<String> {
    let typed = typed.trim();
    let url = if typed.contains("://") {
        typed.to_string()
    } else {
        format!("https://{typed}")
    };
    let ok = (url.starts_with("https://") || url.starts_with("http://"))
        && url.len() <= 2048
        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
        && host(&url).contains('.');
    ok.then_some(url)
}

/// A file-safe id made of a name.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in crate::catalog::fold(name).chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out: String = out.trim_end_matches('-').chars().take(32).collect();
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() {
        "app".into()
    } else {
        out
    }
}

fn desktop_escape(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .replace('\\', "\\\\")
}

/// Adds a web app, or renames the one with the same address. `browser` is how to start Brújula.
pub fn add(data: &Path, name: &str, url: &str, browser: &str) -> std::io::Result<String> {
    let name: String = name
        .chars()
        .filter(|c| !c.is_control())
        .take(40)
        .collect::<String>()
        .trim()
        .to_string();
    let name = if name.is_empty() { host(url) } else { name };
    let mut list = read(data);
    if !list["items"].is_array() {
        list["items"] = json!([]);
    }
    let have = installed(data);
    let id = match have.iter().find(|(_, _, u)| u == url) {
        Some((id, _, _)) => id.clone(),
        None => {
            let base = slug(&name);
            let mut id = base.clone();
            let mut n = 2;
            while have.iter().any(|(other, _, _)| *other == id) {
                id = format!("{base}-{n}");
                n += 1;
            }
            if let Some(items) = list["items"].as_array_mut() {
                items.push(json!({ "id": id, "name": name, "url": url }));
            }
            id
        }
    };
    write_atomic(&list_file(data), &list.to_string())?;
    let exe: String = browser
        .chars()
        .filter(|c| !c.is_control())
        .flat_map(|c| match c {
            '"' | '`' | '$' | '\\' => vec!['\\', c],
            c => vec![c],
        })
        .collect();
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName={name}\nComment={url}\nExec=\"{exe}\" --webapp {id}\nIcon=dev.danielmiguelt.Brujula\nTerminal=false\nStartupNotify=true\nStartupWMClass=dev.danielmiguelt.Brujula.WebApp.w{wm}\nCategories=Network;\nX-Brujula-WebApp={id}\n",
        name = desktop_escape(&name),
        url = desktop_escape(url),
        wm = id.replace('-', "_"),
    );
    write_atomic(&launcher(data, &id), &entry)?;
    Ok(id)
}

/// Removes a web app: its place in the list, its launcher and its own profile.
pub fn remove(data: &Path, id: &str) -> std::io::Result<()> {
    if !valid_id(id) {
        return Err(std::io::Error::from(std::io::ErrorKind::InvalidInput));
    }
    let mut list = read(data);
    if let Some(items) = list["items"].as_array_mut() {
        items.retain(|i| i["id"].as_str() != Some(id));
    }
    write_atomic(&list_file(data), &list.to_string())?;
    let _ = std::fs::remove_file(launcher(data, id));
    let profile = data.join("brujula").join("webapps").join(id);
    if profile.is_dir() {
        std::fs::remove_dir_all(profile)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tienda-web-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn adds_in_brujulas_format_and_removes() {
        let data = data("add");
        std::fs::create_dir_all(data.join("brujula")).expect("folder");
        std::fs::write(
            list_file(&data),
            r#"{"items":[{"id":"correo","name":"Correo","url":"https://mail.example/"}],"other":1}"#,
        )
        .expect("list");
        let id = add(&data, "Correo", "https://web.example/", "brujula").expect("added");
        assert_eq!(id, "correo-2");
        let list = read(&data);
        assert_eq!(list["other"], 1, "what Brújula keeps beside is left alone");
        assert_eq!(list["items"][1]["url"], "https://web.example/");
        let entry = std::fs::read_to_string(launcher(&data, "correo-2")).expect("launcher");
        assert!(entry.contains("Exec=\"brujula\" --webapp correo-2\n"));
        remove(&data, "correo-2").expect("removed");
        assert_eq!(installed(&data).len(), 1);
        assert!(!launcher(&data, "correo-2").exists());
        assert!(remove(&data, "../x").is_err());
        std::fs::remove_dir_all(data).expect("clean");
    }

    #[test]
    fn an_offer_the_person_has_shows_as_installed_with_its_id() {
        let data = data("offer");
        add(&data, "Mi WhatsApp", "https://web.whatsapp.com/", "brujula").expect("added");
        let apps = apps(&data);
        let whatsapp = apps.iter().find(|a| a.name == "WhatsApp").expect("offered");
        assert!(whatsapp.installed);
        assert_eq!(whatsapp.id, "web:mi-whatsapp");
        std::fs::remove_dir_all(data).expect("clean");
    }

    #[test]
    fn completes_typed_addresses() {
        assert_eq!(
            address(" example.com/a "),
            Some("https://example.com/a".into())
        );
        assert_eq!(address("nothing"), None);
        assert_eq!(address("javascript://x.y alert"), None);
        assert_eq!(address("ftp://example.com"), None);
    }
}
