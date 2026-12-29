// SPDX-License-Identifier: GPL-3.0-or-later
//! The editable profile lives in memory until the user confirms the preview.
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::Arc,
};

use ajustes_core::screen_profile::{self, Align, Profile, Timing};

pub(super) type Preview = (usize, (i32, i32), (i32, i32));
type Modes = BTreeMap<String, (i32, i32)>;

#[derive(Clone)]
pub(super) struct Panel {
    pub preferred: Timing,
    pub current: Timing,
    pub choices: BTreeMap<Timing, f64>,
}

type Catalog = BTreeMap<String, Panel>;

impl Panel {
    pub fn nearest(&self, size: (i32, i32), refresh: i32) -> Option<Timing> {
        self.choices
            .keys()
            .filter(|t| (t.width, t.height) == size)
            .min_by_key(|t| t.refresh.abs_diff(refresh))
            .copied()
    }
}

fn parse_catalog(source: &str) -> Option<Catalog> {
    let mut catalog = Catalog::new();
    for line in source.lines() {
        let mut fields = line.split_whitespace();
        let name = fields.next()?;
        let preferred = Timing::parse(fields.next()?)?;
        let current = Timing::parse(fields.next()?)?;
        let mut choices = BTreeMap::new();
        for field in fields {
            let (mode, scale) = field.split_once(':')?;
            let timing = Timing::parse(mode)?;
            let scale = screen_profile::valid_scale(scale)?;
            if choices.insert(timing, scale).is_some() {
                return None;
            }
        }
        if !choices.contains_key(&current)
            || !choices.contains_key(&preferred)
            || catalog.len() >= 64
            || catalog.contains_key(name)
        {
            return None;
        }
        catalog.insert(
            name.to_owned(),
            Panel {
                current,
                preferred,
                choices,
            },
        );
    }
    (!catalog.is_empty()).then_some(catalog)
}

fn connected(root: &Path, card: Option<&str>) -> io::Result<Modes> {
    let mut modes = Modes::new();
    for entry in fs::read_dir(root)?.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let Some((device, port)) = name.to_str().and_then(|n| n.split_once('-')) else {
            continue;
        };
        if !device
            .strip_prefix("card")
            .is_some_and(|n| n.parse::<u32>().is_ok())
            || card.is_some_and(|wanted| wanted != device)
            || fs::read_to_string(path.join("status"))
                .unwrap_or_default()
                .trim()
                != "connected"
        {
            continue;
        }
        let Some(size) = fs::read_to_string(path.join("modes"))
            .ok()
            .and_then(|list| {
                let (w, h) = list.lines().next()?.split_once('x')?;
                let dim = |s: &str| s.parse::<i32>().ok().filter(|v| (1..=65535).contains(v));
                Some((dim(w)?, dim(h)?))
            })
        else {
            continue;
        };
        if modes.insert(port.to_owned(), size).is_some() {
            // The profile format cannot disambiguate identical names on two cards.
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    Ok(modes)
}

#[derive(Clone)]
pub(super) struct Editor {
    path: PathBuf,
    text: Option<String>,
    modes: Modes,
    // The preview and save workers only need a shared snapshot of connector capabilities.
    panels: Arc<Catalog>,
    saved: Profile,
    pub draft: Profile,
}

fn original(path: &Path) -> io::Result<Option<String>> {
    if path.is_symlink() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    screen_profile::read(path)
}

impl Editor {
    pub fn load() -> io::Result<Self> {
        let path = screen_profile::path().ok_or(io::ErrorKind::NotFound)?;
        if let Ok(source) = super::live::catalog() {
            return Self::from_catalog(path, &source);
        }
        // Older compositors can still preview logical arrangements.
        let device = std::env::var("NODALIX_DRM_DEVICE").ok();
        let card = device
            .as_ref()
            .and_then(|d| Path::new(d).file_name()?.to_str())
            .filter(|v| v.starts_with("card"));
        Self::open(path, connected(Path::new("/sys/class/drm"), card)?)
    }

    fn from_catalog(path: PathBuf, source: &str) -> io::Result<Self> {
        let panels = parse_catalog(source).ok_or(io::ErrorKind::InvalidData)?;
        let modes = panels
            .iter()
            .map(|(port, p)| (port.clone(), (p.current.width, p.current.height)))
            .collect();
        let mut editor = Self::open(path, modes)?;
        editor.panels = Arc::new(panels);
        Ok(editor)
    }

    fn open(path: PathBuf, modes: Modes) -> io::Result<Self> {
        let text = original(&path)?;
        let mut draft = match &text {
            None => Profile::default(),
            Some(source) => Profile::parse(source).ok_or(io::ErrorKind::InvalidData)?,
        };
        for port in modes.keys() {
            if draft.rank(port) == draft.ports.len() {
                draft.ports.push((port.clone(), None));
            }
        }
        if draft.ports.len() > 64 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Self {
            path,
            text,
            modes,
            panels: Arc::default(),
            saved: draft.clone(),
            draft,
        })
    }
    pub fn dirty(&self) -> bool {
        self.saved != self.draft
    }
    pub fn undo(&mut self) {
        self.draft = self.saved.clone();
    }
    pub fn panel(&self, index: usize) -> Option<&Panel> {
        self.panels.get(&self.draft.ports.get(index)?.0)
    }

    pub fn timing(&self, index: usize) -> Option<Timing> {
        let panel = self.panel(index)?;
        let port = &self.draft.ports[index].0;
        match self.draft.timings.get(port) {
            Some(mode) if panel.choices.contains_key(mode) => Some(*mode),
            Some(_) => Some(panel.current),
            None => Some(panel.preferred),
        }
    }

    pub fn set_timing(&mut self, index: usize, choice: Option<Timing>) {
        let Some(panel) = self.panel(index) else {
            return;
        };
        let port = self.draft.ports[index].0.clone();
        match choice {
            Some(mode) if panel.choices.contains_key(&mode) => {
                self.draft.timings.insert(port, mode);
            }
            None => {
                self.draft.timings.remove(&port);
            }
            Some(_) => {}
        }
    }

    pub fn estimates_scale(&self) -> bool {
        self.panels.is_empty() && self.draft.ports.iter().any(|(_, scale)| scale.is_none())
    }

    pub fn size(&self, index: usize) -> Option<(i32, i32)> {
        if let Some(timing) = self.timing(index) {
            return Some((timing.width, timing.height));
        }
        self.modes.get(&self.draft.ports.get(index)?.0).copied()
    }
    pub fn layout(&self) -> Vec<Preview> {
        let mut indexes = Vec::new();
        let mut sizes = Vec::new();
        for (i, (_, scale)) in self.draft.ports.iter().enumerate() {
            if let Some((w, h)) = self.size(i) {
                let scale = scale
                    .or_else(|| self.panel(i)?.choices.get(&self.timing(i)?).copied())
                    .unwrap_or(1.);
                let logical = |v| (f64::from(v) / scale).round().max(1.) as i32;
                indexes.push(i);
                sizes.push((logical(w), logical(h)));
            }
        }
        indexes
            .into_iter()
            .zip(self.draft.offsets(&sizes))
            .zip(sizes)
            .map(|((i, at), size)| (i, at, size))
            .collect()
    }
    fn encode(&self) -> io::Result<String> {
        let mut text = String::new();
        // Keep comments with their port, including inline notes and blank lines.
        let mut comments = BTreeMap::new();
        let mut pending = String::new();
        let mut header = true;
        for line in self.text.as_deref().unwrap_or_default().lines() {
            let (body, note) = line
                .split_once('#')
                .map_or((line, String::new()), |(s, n)| (s, format!(" #{n}")));
            if let Some(name) = body.split_whitespace().next() {
                let key = if header { "" } else { name };
                comments.insert(key, (std::mem::take(&mut pending), note));
                header = false;
            } else {
                pending.push_str(line);
                pending.push('\n');
            }
        }
        let mut emit = |key: &str, line: String| {
            let (before, note) = comments.remove(key).unwrap_or_default();
            text.push_str(&before);
            text.push_str(&line);
            text.push_str(&note);
            text.push('\n');
        };
        let direction = if self.draft.vertical { "column" } else { "row" };
        let align = match self.draft.align {
            Align::Start => "start",
            Align::Center => "center",
            Align::End => "end",
        };
        emit("", format!("{direction} {align}"));
        for (port, scale) in &self.draft.ports {
            let value = scale.map_or_else(|| "auto".to_owned(), |v| v.to_string());
            let line = match self.draft.timings.get(port) {
                Some(mode) => format!("{port} {value} {mode}"),
                None => format!("{port} {value}"),
            };
            emit(port, line);
        }
        text.push_str(&pending);
        if Profile::parse(&text).as_ref() != Some(&self.draft) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(text)
    }

    pub fn check_original(&self) -> io::Result<()> {
        if original(&self.path)? != self.text {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        Ok(())
    }

    pub fn checked_text(&self) -> io::Result<String> {
        self.check_original()?;
        self.encode()
    }

    pub fn save(&mut self) -> io::Result<()> {
        let text = self.encode()?;
        let dir = self.path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        let tmp = dir.join(format!(".screens.{}.tmp", std::process::id()));
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)?;
        let result = (|| -> io::Result<()> {
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
            self.check_original()?;
            if self.text.is_none() {
                fs::hard_link(&tmp, &self.path)
            } else {
                fs::rename(&tmp, &self.path)
            }
        })();
        if result.is_err() || self.text.is_none() {
            let _ = fs::remove_file(&tmp);
        }
        result?;
        self.text = Some(text);
        self.saved = self.draft.clone();
        Ok(())
    }
}

#[cfg(test)]
impl Editor {
    pub fn example_at(path: PathBuf) -> Self {
        Self {
            path,
            ..Self::example()
        }
    }
    pub fn example() -> Self {
        let saved = Profile::parse("row center\neDP-1 1.25\nDP-1 1.5\n").unwrap();
        Self {
            path: PathBuf::new(),
            text: None,
            panels: Arc::default(),
            modes: Modes::from([
                ("eDP-1".into(), (1920, 1200)),
                ("DP-1".into(), (3840, 2160)),
            ]),
            draft: saved.clone(),
            saved,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{symlink, PermissionsExt};

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn scratch(name: &str) -> Scratch {
        let path =
            std::env::temp_dir().join(format!("nodalix-displays-{name}-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Scratch(path)
    }

    #[test]
    fn only_advertised_timings_move_the_preview_and_survive_a_round_trip() {
        let dir = scratch("timings");
        let path = dir.0.join("screens.conf");
        let source = "DP-1 3840x2160@60000 3840x2160@60000 3840x2160@60000:2 \
                      1920x1080@59940:1 1920x1080@120000:1";
        let mut editor = Editor::from_catalog(path.clone(), source).unwrap();
        assert_eq!(editor.layout()[0].2, (1920, 1080));
        assert!(!editor.estimates_scale());
        let snapshot = editor.clone();
        assert!(Arc::ptr_eq(&editor.panels, &snapshot.panels));
        editor.set_timing(0, Timing::parse("1920x1080@60000"));
        assert!(!editor.dirty());
        let next = editor.panel(0).unwrap().nearest((1920, 1080), 60000);
        assert_eq!(next.unwrap().refresh, 59940);
        editor.set_timing(0, next);
        assert_eq!(snapshot.size(0), Some((3840, 2160)));
        assert_eq!(editor.size(0), Some((1920, 1080)));
        assert_eq!(editor.layout()[0].2, (1920, 1080));
        assert!(!path.exists());
        editor.save().unwrap();
        let mut reopened = Editor::from_catalog(path, source).unwrap();
        assert_eq!(reopened.timing(0), next);
        reopened.set_timing(0, None);
        assert_eq!(reopened.size(0), Some((3840, 2160)));
        reopened.undo();
        assert_eq!(reopened.timing(0), next);
    }

    #[test]
    fn catalog_requires_real_current_and_preferred_modes() {
        let head = "DP-1 800x600@60000 800x600@60000";
        assert!(parse_catalog(head).is_none());
        assert!(parse_catalog(&format!("{head} 800x600@59940:1")).is_none());
        assert!(parse_catalog(&format!("{head} 800x600@60000:NaN")).is_none());
        let valid = format!("{head} 800x600@60000:1");
        assert!(parse_catalog(&format!("{valid}\n{valid}")).is_none());
    }

    #[test]
    fn only_connected_ports_with_a_readable_mode_are_offered() {
        let dir = scratch("scan");
        for (port, status, mode) in [
            ("card0-eDP-1", "connected", "1920x1080\n1280x720"),
            ("card0-DP-1", "disconnected", "800x600"),
            ("card0-DP-2", "connected", "0x1200"),
            ("card1-eDP-1", "connected", "1280x800"),
        ] {
            let path = dir.0.join(port);
            fs::create_dir(&path).unwrap();
            fs::write(path.join("status"), status).unwrap();
            fs::write(path.join("modes"), mode).unwrap();
        }
        let ports = connected(&dir.0, Some("card0")).unwrap();
        assert_eq!(ports, Modes::from([("eDP-1".into(), (1920, 1080))]));
        assert!(connected(&dir.0, None).is_err());
    }

    #[test]
    fn layout_skips_unplugged_displays_and_keeps_their_notes_and_scale() {
        let dir = scratch("note");
        let path = dir.0.join("screens.conf");
        fs::write(
            &path,
            "# Home\nrow center\nDP-1 1.5 # Studio\n# Portable\neDP-1 1.25\nHDMI-A-1 1.4\n",
        )
        .unwrap();
        let ports = Modes::from([
            ("eDP-1".into(), (1920, 1200)),
            ("DP-1".into(), (3840, 2160)),
        ]);
        let mut editor = Editor::open(path.clone(), ports).unwrap();
        assert_eq!(
            editor.layout(),
            vec![(0, (0, 0), (2560, 1440)), (1, (2560, 240), (1536, 960))]
        );
        editor.draft.ports.swap(0, 1);
        editor.draft.vertical = true;
        assert!(editor.dirty());
        assert_eq!(editor.layout()[0], (0, (512, 0), (1536, 960)));
        editor.save().unwrap();
        assert!(!editor.dirty());
        assert_eq!(
            fs::read_to_string(path).unwrap(),
            "# Home\ncolumn center\n# Portable\neDP-1 1.25\nDP-1 1.5 # Studio\nHDMI-A-1 1.4\n"
        );
        editor.draft.ports[0].1 = None;
        editor.undo();
        assert_eq!(editor.draft.ports[0].1, Some(1.25));
    }

    #[test]
    fn private_creation_and_conflicting_or_malformed_files() {
        let dir = scratch("conflict");
        let path = dir.0.join("nodalix/screens.conf");
        let mut editor =
            Editor::open(path.clone(), Modes::from([("DP-1".into(), (1920, 1200))])).unwrap();
        assert!(!path.exists());
        editor.draft.ports[0].1 = Some(1.75);
        editor.save().unwrap();
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        fs::write(&path, "row end\n").unwrap();
        assert_eq!(
            editor.save().unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "row end\n");
        fs::write(&path, "bad").unwrap();
        assert!(Editor::open(path.clone(), Modes::new()).is_err());
        fs::write(&path, "row start\n").unwrap();
        let link = dir.0.join("other");
        symlink(&path, &link).unwrap();
        assert!(Editor::open(link, Modes::new()).is_err());
        assert!(Editor::open(dir.0.clone(), Modes::new()).is_err());
        fs::write(&path, " ".repeat(16385)).unwrap();
        assert!(Editor::open(path, Modes::new()).is_err());
    }
}
