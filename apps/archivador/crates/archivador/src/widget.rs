// SPDX-License-Identifier: GPL-3.0-or-later
//! The shell needs a short list of ordinary, visible documents. The file
//! manager owns XBEL parsing, visit order and network mount exclusions.
use std::fs;
use std::path::Path;

fn visible(path: &Path) -> bool {
    if !path.is_absolute() || !path.is_file() {
        return false;
    }
    for child in path.ancestors() {
        let Some(parent) = child.parent() else { break };
        let Some(name) = child.file_name().and_then(|n| n.to_str()) else {
            return false;
        };
        if name.starts_with('.') || child.is_symlink() {
            return false;
        }
        // Entry::at does not know the folder's hidden names. They are normally
        // assigned when reading the entire directory, which we can avoid here.
        let hidden = parent.join(".hidden");
        match hidden.symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Ok(meta) if meta.is_file() && meta.len() <= 1024 * 1024 => {
                let Ok(list) = fs::read_to_string(hidden) else {
                    return false;
                };
                if list.lines().any(|line| line.trim() == name) {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}

pub fn documents(list: &Path, limit: usize) -> Vec<String> {
    archivador_core::recent::load(list)
        .into_iter()
        .filter(|f| !f.is_dir && !f.is_link && !f.is_hidden() && visible(&f.path))
        .filter_map(|f| f.path.into_os_string().into_string().ok())
        .take(limit.min(32))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_three_visible_documents_reach_the_desktop_in_visit_order() {
        let dir = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("archivador-widget-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::create_dir(dir.join("private")).unwrap();
        fs::create_dir(dir.join("empty")).unwrap();
        fs::write(dir.join(".hidden"), "private\nsecret.pdf\n").unwrap();
        let mut xbel = String::new();
        for (i, name) in [
            "a",
            "b",
            "c",
            "d",
            "private/report",
            "secret.pdf",
            ".file",
            "empty",
            "link",
        ]
        .into_iter()
        .enumerate()
        {
            let path = dir.join(name);
            if name == "link" {
                std::os::unix::fs::symlink(dir.join("c"), &path).unwrap();
            } else if name != "empty" {
                fs::write(&path, "text").unwrap();
            }
            xbel.push_str(&format!(
                r#"<bookmark href="file://{}" visited="2026-03-01T10:00:0{i}Z"/>"#,
                path.display()
            ));
        }
        let list = dir.join("recent.xbel");
        assert!(documents(&list, 3).is_empty());
        fs::write(&list, xbel).unwrap();
        let found = documents(&list, 3);
        assert_eq!(
            documents(&list, 32),
            ["d", "c", "b", "a"].map(|name| dir.join(name).display().to_string())
        );
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            found,
            ["d", "c", "b"].map(|name| dir.join(name).display().to_string())
        );
    }
}
