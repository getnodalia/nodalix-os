//! Read-only discovery. NXPM keeps ownership of its own packages. An external
//! installation is never imported, updated or removed by the Store.
use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copy {
    pub program: String,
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

pub fn discover<'a>(data: &Path, ids: impl IntoIterator<Item = &'a str>) -> Copies {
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
        let (program, version) = if let Some(path) = registered {
            (
                path.to_owned(),
                record["version"].as_str().unwrap_or_default().to_owned(),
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
            let menu = data.join(format!("applications/dev.danielmiguelt.{bundle}.desktop"));
            let Some(program) = read_small(&menu)
                .and_then(|s| entry(&s))
                .filter(|p| image(p))
            else {
                continue;
            };
            (program, String::new())
        };
        if let Some(program) = program
            .to_str()
            .filter(|s| !s.chars().any(char::is_control))
        {
            found.insert(
                id.into(),
                Copy {
                    program: program.into(),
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
            discover(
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
