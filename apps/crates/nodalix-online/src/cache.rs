//! Answers kept on disk, one file per address: when it stops being fresh, the server's date for
//! it (to ask only whether it changed) and the answer itself.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Seconds since 1970.
    pub expires: i64,
    pub last_modified: String,
    pub body: Vec<u8>,
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

pub fn path(dir: &Path, address: &str) -> PathBuf {
    let name = glib::compute_checksum_for_string(glib::ChecksumType::Sha256, address)
        .map_or_else(|| "unnamed".to_string(), |s| s.to_string());
    dir.join(name)
}

pub fn read(path: &Path) -> Option<Entry> {
    let data = std::fs::read(path).ok()?;
    let mut parts = data.splitn(3, |b| *b == b'\n');
    let expires = std::str::from_utf8(parts.next()?).ok()?.parse().ok()?;
    let last_modified = std::str::from_utf8(parts.next()?).ok()?.to_string();
    Some(Entry {
        expires,
        last_modified,
        body: parts.next()?.to_vec(),
    })
}

pub fn write(path: &Path, entry: &Entry) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // A window and the clock can refresh the same URL concurrently. Never
    // truncate a temporary file belonging to a different writer.
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let (beside, mut file) = loop {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_extension(format!("new-{}-{id}", std::process::id()));
        match std::fs::File::create_new(&tmp) {
            Ok(file) => break (tmp, file),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    let result = (|| {
        writeln!(file, "{}", entry.expires)?;
        writeln!(file, "{}", entry.last_modified.replace(['\n', '\r'], " "))?;
        file.write_all(&entry.body)?;
        drop(file);
        std::fs::rename(&beside, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(beside);
    }
    result
}

/// Removes answers nobody has asked about for `age`.
pub fn prune(dir: &Path, age: Duration) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|m| m.elapsed().ok())
            .is_some_and(|since| since > age);
        if old {
            // A file that stays is only some disk space.
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// How long an answer stays fresh: what `Cache-Control` says, else `Expires`, else `fallback`.
pub fn expiry(
    now: i64,
    cache_control: Option<&str>,
    expires: Option<i64>,
    fallback: Duration,
) -> i64 {
    let max_age = cache_control.and_then(|value| {
        value.split(',').find_map(|part| {
            let part = part.trim();
            if part.eq_ignore_ascii_case("no-cache") || part.eq_ignore_ascii_case("no-store") {
                return Some(0);
            }
            part.strip_prefix("max-age=")?.parse::<i64>().ok()
        })
    });
    match (max_age, expires) {
        (Some(seconds), _) => now.saturating_add(seconds.max(0)),
        (None, Some(at)) => at,
        (None, None) => now.saturating_add(i64::try_from(fallback.as_secs()).unwrap_or(i64::MAX)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_survives_being_written_and_read() {
        let dir = std::env::temp_dir().join(format!("nodalix-cache-{}", std::process::id()));
        let file = path(&dir, "https://example.org/?a=1");
        let entry = Entry {
            expires: 12,
            last_modified: "Tue, 01 Dec 2026 00:00:00 GMT".into(),
            body: b"line\nanother\n".to_vec(),
        };
        write(&file, &entry).unwrap();
        assert_eq!(read(&file), Some(entry));
        std::fs::write(&file, "rubbish").unwrap();
        assert_eq!(read(&file), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn concurrent_updates_publish_complete_entries() {
        let dir = std::env::temp_dir().join(format!("nodalix-writers-{}", std::process::id()));
        let target = dir.join("forecast");
        std::thread::scope(|scope| {
            for n in 1..=8u8 {
                let target = &target;
                scope.spawn(move || {
                    let entry = Entry {
                        expires: i64::from(n),
                        last_modified: n.to_string(),
                        body: vec![n; 32_768],
                    };
                    write(target, &entry).unwrap();
                    let found = read(target).unwrap();
                    assert_eq!(found.last_modified, found.expires.to_string());
                    assert_eq!(
                        found.body,
                        vec![u8::try_from(found.expires).unwrap(); 32_768]
                    );
                });
            }
        });
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_server_says_how_long_an_answer_lasts() {
        let hour = Duration::from_secs(3600);
        assert_eq!(
            expiry(100, Some("public, max-age=60"), Some(500), hour),
            160
        );
        assert_eq!(expiry(100, Some("no-cache"), Some(500), hour), 100);
        assert_eq!(expiry(100, Some("public"), Some(500), hour), 500);
        assert_eq!(expiry(100, None, None, hour), 3700);
    }
}
