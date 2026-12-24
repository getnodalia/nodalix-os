//! What the desktop, a browser or a file manager hands the Store to open.

use std::path::PathBuf;

/// A `.flatpakref` is a few lines and a key: more than this is not one.
pub const REF_LIMIT: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    /// An app by its AppStream id (`appstream:`, `flatpak:`).
    App(String),
    /// An app by the id the Store knows it by.
    Store(String),
    /// Words to search for.
    Search(String),
    /// A `.flatpakref` on the web (`flatpak+https:`).
    RemoteRef(String),
    /// A `.flatpakref` file.
    RefFile(PathBuf),
    /// A `.flatpak` bundle.
    Bundle(PathBuf),
    /// An AppStream description of an app (`.metainfo.xml`, `.appdata.xml`).
    Metainfo(PathBuf),
    /// An AppImage or a Debian package to add.
    Import(PathBuf),
}

/// What an argument asks for; `None` when it is not something the Store opens.
pub fn parse(argument: &str) -> Option<Link> {
    let after = |scheme: &str| {
        argument
            .strip_prefix(scheme)
            .map(|rest| rest.trim_start_matches('/'))
    };
    if let Some(named) = after("appstream:").or_else(|| after("flatpak:")) {
        let named = named.trim_end_matches('/').trim_end_matches(".desktop");
        return app_id(named).then(|| Link::App(named.to_string()));
    }
    if let Some(rest) = argument.strip_prefix("flatpak+https:") {
        let address = format!("https:{rest}");
        return web(&address).then_some(Link::RemoteRef(address));
    }
    if let Some(id) = argument.strip_prefix("store:") {
        return Some(Link::Store(id.to_string()));
    }
    if let Some(words) = argument.strip_prefix("search:") {
        return Some(Link::Search(words.to_string()));
    }
    if !argument.starts_with('/') {
        return None;
    }
    let lower = argument.to_lowercase();
    let path = PathBuf::from(argument);
    let ends = |endings: &[&str]| endings.iter().any(|e| lower.ends_with(e));
    if ends(&[".flatpakref"]) {
        Some(Link::RefFile(path))
    } else if ends(&[".flatpak"]) {
        Some(Link::Bundle(path))
    } else if ends(&[".metainfo.xml", ".appdata.xml"]) {
        Some(Link::Metainfo(path))
    } else if ends(&[".appimage", ".deb"]) {
        Some(Link::Import(path))
    } else {
        None
    }
}

/// Letters, digits, dots, dashes and underscores: nothing that could be read as anything else.
fn app_id(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// A plain `https` address with a host, and no spaces or control characters.
fn web(address: &str) -> bool {
    host(address).is_some() && !address.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// The host of an `https` address, without what could disguise it (`name@host`).
pub fn host(address: &str) -> Option<&str> {
    let rest = address.strip_prefix("https://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?;
    (!host.is_empty()).then_some(host)
}

/// What a `.flatpakref` says it installs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FlatpakRef {
    pub name: String,
    pub title: String,
    /// The repository it comes from, which is added with it.
    pub url: String,
}

/// Reads the `[Flatpak Ref]` group; `None` without a name and an address.
pub fn flatpak_ref(text: &str) -> Option<FlatpakRef> {
    let mut found = FlatpakRef::default();
    let mut inside = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            inside = line == "[Flatpak Ref]";
        } else if let Some((key, value)) = line.split_once('=').filter(|_| inside) {
            let value = value.trim().to_string();
            match key.trim() {
                "Name" => found.name = value,
                "Title" => found.title = value,
                "Url" => found.url = value,
                _ => {}
            }
        }
    }
    (app_id(&found.name) && !found.url.is_empty()).then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_and_files_are_told_apart() {
        for (argument, link) in [
            ("appstream:org.gimp.GIMP", Link::App("org.gimp.GIMP".into())),
            (
                "appstream://org.gimp.GIMP.desktop",
                Link::App("org.gimp.GIMP".into()),
            ),
            ("flatpak:org.gimp.GIMP", Link::App("org.gimp.GIMP".into())),
            (
                "flatpak+https://dl.flathub.org/repo/appstream/org.gimp.GIMP.flatpakref",
                Link::RemoteRef(
                    "https://dl.flathub.org/repo/appstream/org.gimp.GIMP.flatpakref".into(),
                ),
            ),
            (
                "store:nodalia:brujula",
                Link::Store("nodalia:brujula".into()),
            ),
            ("search:paint", Link::Search("paint".into())),
            (
                "/home/a/x.flatpakref",
                Link::RefFile("/home/a/x.flatpakref".into()),
            ),
            (
                "/home/a/x.flatpak",
                Link::Bundle("/home/a/x.flatpak".into()),
            ),
            (
                "/home/a/org.x.metainfo.xml",
                Link::Metainfo("/home/a/org.x.metainfo.xml".into()),
            ),
            (
                "/home/a/X.AppImage",
                Link::Import("/home/a/X.AppImage".into()),
            ),
            ("/home/a/x.deb", Link::Import("/home/a/x.deb".into())),
        ] {
            assert_eq!(parse(argument), Some(link), "{argument}");
        }
        for other in [
            "/home/a/notes.txt",
            "appstream:",
            "appstream:../../etc",
            "flatpak+https:nothing",
            "flatpak+https://a b/x.flatpakref",
            "--system",
            "x.flatpak",
        ] {
            assert_eq!(parse(other), None, "{other}");
        }
    }

    #[test]
    fn the_host_is_the_one_really_asked() {
        assert_eq!(
            host("https://flathub.org@evil.example/x"),
            Some("evil.example")
        );
        assert_eq!(host("http://flathub.org/x"), None);
        assert_eq!(host("https://"), None);
    }

    #[test]
    fn a_ref_says_its_name_and_where_it_comes_from() {
        let text = "[Flatpak Ref]\nName=org.x.Paint\nTitle=Paint\nUrl=https://repo.example/repo\n\
                    [Other]\nName=org.evil.App\n";
        let found = flatpak_ref(text).unwrap();
        assert_eq!(found.name, "org.x.Paint");
        assert_eq!(found.title, "Paint");
        assert_eq!(found.url, "https://repo.example/repo");
        assert_eq!(flatpak_ref("[Flatpak Ref]\nName=org.x.Paint\n"), None);
        assert_eq!(flatpak_ref("nonsense"), None);
    }
}
