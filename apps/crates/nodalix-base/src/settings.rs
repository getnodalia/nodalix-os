//! The few choices an app remembers, in `~/.config/nodalix/<app>.ini`.

use std::path::PathBuf;

const GROUP: &str = "Settings";

pub struct Settings {
    file: glib::KeyFile,
    path: PathBuf,
}

impl Settings {
    pub fn open(app: &str) -> Self {
        Self::at(
            glib::user_config_dir()
                .join("nodalix")
                .join(format!("{app}.ini")),
        )
    }

    /// The choices kept in the file at `path`.
    pub fn at(path: PathBuf) -> Self {
        let file = glib::KeyFile::new();
        // A missing or damaged file means nothing was chosen yet.
        let _ = file.load_from_file(&path, glib::KeyFileFlags::NONE);
        Self { file, path }
    }

    pub fn text(&self, key: &str) -> Option<String> {
        self.file.string(GROUP, key).ok().map(|s| s.to_string())
    }

    pub fn flag(&self, key: &str, default: bool) -> bool {
        self.file.boolean(GROUP, key).unwrap_or(default)
    }

    pub fn list(&self, key: &str) -> Vec<String> {
        self.file
            .string_list(GROUP, key)
            .map(|l| l.iter().map(|s| s.to_string()).collect())
            .unwrap_or_default()
    }

    pub fn set_text(&self, key: &str, value: &str) {
        self.file.set_string(GROUP, key, value);
        self.save();
    }

    pub fn set_flag(&self, key: &str, value: bool) {
        self.file.set_boolean(GROUP, key, value);
        self.save();
    }

    pub fn set_list(&self, key: &str, values: &[String]) {
        // A key file's list is its items, each with `;` and `\\` escaped, ended by `;`.
        let joined: String = values
            .iter()
            .map(|v| format!("{};", v.replace('\\', "\\\\").replace(';', "\\;")))
            .collect();
        self.file.set_value(GROUP, key, &joined);
        self.save();
    }

    /// Losing a choice is not worth interrupting anyone for; it is only reported to the log.
    fn save(&self) {
        let written = self
            .path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .map_err(|e| e.to_string())
            .and_then(|()| {
                self.file
                    .save_to_file(&self.path)
                    .map_err(|e| e.to_string())
            });
        if let Err(error) = written {
            glib::g_warning!("nodalix", "{}: {error}", self.path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_survive_being_written_and_read() {
        let dir = std::env::temp_dir().join(format!("nodalix-settings-{}", std::process::id()));
        let path = dir.join("app.ini");
        let settings = Settings::at(path.clone());
        assert!(settings.flag("monday", true));
        settings.set_flag("monday", false);
        settings.set_text("view", "week");
        settings.set_list("places", &["a;b".into(), "c\\d".into()]);
        let back = Settings::at(path);
        assert!(!back.flag("monday", true));
        assert_eq!(back.text("view").as_deref(), Some("week"));
        assert_eq!(back.list("places"), ["a;b", "c\\d"]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
