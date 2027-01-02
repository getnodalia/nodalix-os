//! Read-only discovery. NXPM keeps ownership of its own packages. An external
//! installation is never imported, updated or removed by the Store.
use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copy {
    pub program: String,
    pub launcher: bool,
    pub version: String,
}

pub type Copies = HashMap<String, Copy>;

fn read_small(file: &Path) -> Option<String> {
    use std::io::Read;
    const MAX: u64 = 512 * 1024;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX {
        return None;
    }
    let mut text = String::new();
    std::fs::File::open(file)
        .ok()?
        .take(MAX + 1)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() <= MAX as usize).then_some(text)
}

fn executable(path: &Path) -> bool {
    path.is_absolute()
        && path
            .metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn image(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("AppImage"))
        && executable(path)
}

// Launcher quotes one path and appends %F. Decode just that format. Never
// interpret a shell command, env, flags, desktop actions or another field code.
fn entry(text: &str) -> Option<PathBuf> {
    let mut lines = text.lines();
    if lines.next()? != "[Desktop Entry]" {
        return None;
    }
    let fields: Vec<_> = lines.take_while(|line| !line.starts_with('[')).collect();
    if !fields.contains(&"X-Nodalia-Launcher=true")
        || !fields.contains(&"Type=Application")
        || fields.contains(&"Hidden=true")
    {
        return None;
    }
    let mut exec = fields.iter().filter_map(|line| line.strip_prefix("Exec="));
    let value = exec.next()?.strip_prefix('"')?.strip_suffix("\" %F")?;
    if exec.next().is_some() {
        return None;
    }
    let raw = value.replace("\\\\", "\\");
    let mut chars = raw.chars();
    let mut path = String::new();
    while let Some(c) = chars.next() {
        match c {
            '\\' => path.push(chars.next()?),
            '%' if chars.next()? == '%' => path.push('%'),
            '"' | '%' => return None,
            c if c.is_control() => return None,
            c => path.push(c),
        }
    }
    Some(path.into())
}

fn native_entry(menu: &Path, slug: &str) -> bool {
    let Some(text) = read_small(menu) else {
        return false;
    };
    let mut keys = text.lines();
    if keys.next() != Some("[Desktop Entry]") {
        return false;
    }
    let fields: Vec<_> = keys.take_while(|s| !s.starts_with('[')).collect();
    if !fields.contains(&"Type=Application") || fields.contains(&"Hidden=true") {
        return false;
    }
    let mut exec = fields.iter().filter_map(|line| line.strip_prefix("Exec="));
    let name = exec.next().and_then(|s| s.split_ascii_whitespace().next());
    let absolute = format!("/usr/bin/{slug}");
    exec.next().is_none() && (name == Some(slug) || name == Some(absolute.as_str()))
}

// Native packages and Flatpak exports do not need a Launcher receipt. Never
// launch a same-named executable from PATH or evaluate an arbitrary Exec line.
fn package(data: &Path, system: &Path, slug: &str, bundle: &str) -> Option<PathBuf> {
    let program = system.join("usr/bin").join(slug);
    let menu = system.join(format!("usr/share/applications/{bundle}.desktop"));
    if executable(&program) && native_entry(&menu, slug) {
        return Some(program);
    }
    for root in [data.join("flatpak"), system.join("var/lib/flatpak")] {
        let export = root.join("exports/bin").join(bundle);
        let deployed = root.join(format!("app/{bundle}/current/active/metadata"));
        if executable(&export) && deployed.is_file() {
            return Some(export);
        }
    }
    None
}

pub fn discover<'a>(data: &Path, ids: impl IntoIterator<Item = &'a str>) -> Copies {
    discover_with_root(data, Path::new("/"), ids)
}

fn discover_with_root<'a>(
    data: &Path,
    system: &Path,
    ids: impl IntoIterator<Item = &'a str>,
) -> Copies {
    let root = data.join("nodalia-launcher");
    let manifest: serde_json::Value = read_small(&root.join("installed.json"))
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    let mut found = Copies::new();
    for id in ids {
        let Some(slug) = id.strip_prefix("nodalia:") else {
            continue;
        };
        if slug.is_empty()
            || slug.len() > 80
            || !slug
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            continue;
        }
        let record = &manifest["apps"][slug];
        let registered =
            record["path"]
                .as_str()
                .map(Path::new)
                .filter(|path| match record["kind"].as_str() {
                    Some("AppImage") => image(path),
                    Some("TarGz") => {
                        *path == root.join("apps").join(slug).join("bin").join(slug)
                            && executable(path)
                    }
                    _ => false,
                });
        let (program, version, launcher) = if let Some(path) = registered {
            (
                path.to_owned(),
                record["version"].as_str().unwrap_or_default().to_owned(),
                true,
            )
        } else {
            let bundle = slug
                .split('-')
                .map(|word| {
                    let mut chars = word.chars();
                    chars
                        .next()
                        .map(|first| format!("{}{}", first.to_ascii_uppercase(), chars.as_str()))
                        .unwrap_or_default()
                })
                .collect::<String>();
            let bundle = format!("dev.danielmiguelt.{bundle}");
            let menu = data.join(format!("applications/{bundle}.desktop"));
            let image = read_small(&menu)
                .and_then(|s| entry(&s))
                .filter(|p| image(p));
            if let Some(program) = image {
                (program, String::new(), true)
            } else if let Some(program) = package(data, system, slug, &bundle) {
                (program, String::new(), false)
            } else {
                continue;
            }
        };
        if let Some(program) = program
            .to_str()
            .filter(|s| !s.chars().any(char::is_control))
        {
            found.insert(
                id.into(),
                Copy {
                    program: program.into(),
                    launcher,
                    version,
                },
            );
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn native_and_flatpak_need_matching_installations() {
        let dir = std::env::temp_dir().join(format!("package-store-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let data = dir.join("home");
        let binary = dir.join("usr/bin/pluma");
        let menu = dir.join("usr/share/applications/dev.danielmiguelt.Pluma.desktop");
        let flat = data.join("flatpak");
        let export = flat.join("exports/bin/dev.danielmiguelt.Celdas");
        let metadata = flat.join("app/dev.danielmiguelt.Celdas/current/active/metadata");
        for file in [&binary, &menu, &export, &metadata] {
            fs::create_dir_all(file.parent().unwrap()).unwrap();
        }
        for file in [&binary, &export] {
            fs::write(file, b"").unwrap();
            fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let scan = || discover_with_root(&data, &dir, ["nodalia:pluma", "nodalia:celdas"]);
        let header = "[Desktop Entry]\nType=Application\nExec=";
        fs::write(&menu, format!("{header}pluma-other %F")).unwrap();
        assert!(scan().is_empty());
        fs::write(menu, format!("{header}/usr/bin/pluma %F")).unwrap();
        fs::write(metadata, b"[Application]").unwrap();
        let found = scan();
        assert_eq!(found["nodalia:pluma"].program, binary.to_str().unwrap());
        assert_eq!(found["nodalia:celdas"].program, export.to_str().unwrap());
        assert!(found.values().all(|copy| !copy.launcher));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn pluma_and_celdas_follow_real_executables_not_stale_records() {
        let dir = std::env::temp_dir().join(format!("launcher-store-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let data = dir.join("nodalia-launcher");
        fs::create_dir(&data).unwrap();
        let app = dir.join("Mis apps 100%").join("Pluma-1.0.AppImage");
        fs::create_dir(app.parent().unwrap()).unwrap();
        fs::write(&app, b"").unwrap();
        let sheet = data.join("apps/celdas/bin/celdas");
        fs::create_dir_all(sheet.parent().unwrap()).unwrap();
        fs::write(&sheet, b"").unwrap();
        fs::set_permissions(&sheet, fs::Permissions::from_mode(0o755)).unwrap();
        let manifest = data.join("installed.json");
        fs::write(
            &manifest,
            serde_json::json!({"apps":{
                "pluma":{"version":"1.0","kind":"AppImage","path":app},
                "celdas":{"version":"2.0","kind":"TarGz","path":sheet},
                "luz":{"kind":"AppImage","path":"/bin/sh"}
            }})
            .to_string(),
        )
        .unwrap();
        let scan = || {
            discover_with_root(
                &dir,
                &dir,
                [
                    "nodalia:pluma",
                    "nodalia:celdas",
                    "vendor:pluma",
                    "nodalia:luz",
                    "nodalia:../pluma",
                ],
            )
        };
        assert_eq!(scan().len(), 1);
        fs::set_permissions(&app, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(scan().len(), 2);
        assert_eq!(scan()["nodalia:pluma"].version, "1.0");
        assert_eq!(scan()["nodalia:celdas"].program, sheet.to_str().unwrap());
        fs::write(manifest, "{").unwrap();
        assert!(scan().is_empty());
        fs::create_dir(dir.join("applications")).unwrap();
        let desktop = dir.join("applications/dev.danielmiguelt.Pluma.desktop");
        let text = format!(
            "[Desktop Entry]\nType=Application\nExec=\"{}\" %F\nX-Nodalia-Launcher=true\n",
            app.display().to_string().replace('%', "%%")
        );
        fs::write(&desktop, &text).unwrap();
        assert_eq!(scan()["nodalia:pluma"].program, app.to_str().unwrap());
        assert!(entry(&text.replace(" %F", " --other %F")).is_none());
        assert!(entry(&text.replace("Launcher=true", "Launcher=false")).is_none());
        fs::remove_file(app).unwrap();
        assert!(scan().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }
}
