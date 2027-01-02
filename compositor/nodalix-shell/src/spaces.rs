// SPDX-License-Identifier: GPL-3.0-or-later
//! Workspace numbers select stable mode IDs. Names never become filenames.
//! In particular deleting a mode must not renumber the remaining docks.
use serde_json::json;
use std::{collections::BTreeMap, fs, io, path::PathBuf};

pub const PRESETS: [&str; 3] = ["Hoy", "Trabajo", "Juego"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mode {
    pub id: u32,
    pub name: String,
    pub template: usize,
    pub private_dock: bool,
}

impl Mode {
    pub fn file(&self) -> String {
        if self.id <= 3 {
            "widgets".into()
        } else {
            format!("widgets-{}", self.id)
        }
    }

    pub fn dock(&self) -> u32 {
        if self.private_dock { self.id } else { 0 }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lock {
    pub compact: bool,
    pub hide_name: bool,
    pub weather: bool,
    pub battery: bool,
    pub utc: bool,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Book {
    pub modes: Vec<Mode>,
    pub assignments: BTreeMap<usize, u32>,
    pub lock: Lock,
    next: u32,
}

impl Default for Book {
    fn default() -> Self {
        Self {
            modes: PRESETS
                .iter()
                .enumerate()
                .map(|(i, name)| Mode {
                    id: i as u32 + 1,
                    name: name.to_string(),
                    template: i,
                    private_dock: false,
                })
                .collect(),
            assignments: BTreeMap::new(),
            lock: Lock::default(),
            next: 4,
        }
    }
}

pub fn directory() -> Option<PathBuf> {
    let path = |key| {
        std::env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    Some(
        path("XDG_CONFIG_HOME")
            .or_else(|| path("HOME").map(|p| p.join(".config")))?
            .join("nodalix"),
    )
}

fn valid(text: &str, max: usize) -> bool {
    !text.chars().any(char::is_control) && text.chars().count() <= max
}

impl Book {
    pub fn assigned(&self, workspace: usize) -> &Mode {
        self.assignments
            .get(&workspace)
            .and_then(|id| self.modes.iter().find(|mode| mode.id == *id))
            .unwrap_or(&self.modes[0])
    }

    pub fn create(&mut self, name: &str, template: usize) -> Option<u32> {
        let name = name.trim();
        if self.modes.len() >= 32
            || template >= PRESETS.len()
            || name.is_empty()
            || !valid(name, 24)
            || self
                .modes
                .iter()
                .any(|m| m.name.to_lowercase() == name.to_lowercase())
        {
            return None;
        }
        let id = self.next;
        self.next = id.checked_add(1)?;
        self.modes.push(Mode {
            id,
            name: name.into(),
            template,
            private_dock: false,
        });
        Some(id)
    }

    pub fn remove(&mut self, id: u32) {
        if id > 3 {
            self.modes.retain(|m| m.id != id);
            self.assignments.retain(|_, v| *v != id);
        }
    }

    pub fn encode(&self) -> String {
        let modes: Vec<_> = self
            .modes
            .iter()
            .map(|m| (m.id, &m.name, m.template, m.private_dock))
            .collect();
        let l = &self.lock;
        json!([
            1,
            self.next,
            modes,
            self.assignments,
            [
                l.compact,
                l.hide_name,
                l.weather,
                l.battery,
                l.utc,
                l.message
            ]
        ])
        .to_string()
    }

    fn parse(text: &str) -> Option<Self> {
        type Row = (u32, String, usize, bool);
        type Record = (
            u8,
            u32,
            Vec<Row>,
            BTreeMap<usize, u32>,
            (bool, bool, bool, bool, bool, String),
        );
        let (1, next, rows, assignments, (compact, hide_name, weather, battery, utc, message)) =
            serde_json::from_str::<Record>(text).ok()?
        else {
            return None;
        };
        if !(3..=32).contains(&rows.len()) || !valid(&message, 64) {
            return None;
        }
        let mut book = Self::default();
        for (i, (id, name, template, private_dock)) in rows.into_iter().enumerate() {
            if i < 3 {
                let mode = &mut book.modes[i];
                if id != mode.id || name != mode.name || template != i {
                    return None;
                }
                mode.private_dock = private_dock;
            } else {
                if id < book.next {
                    return None;
                }
                book.next = id;
                book.create(&name, template)?;
                book.modes.last_mut()?.private_dock = private_dock;
            }
        }
        if next < book.next
            || assignments
                .values()
                .any(|id| !book.modes.iter().any(|m| m.id == *id))
        {
            return None;
        }
        book.assignments = assignments;
        book.next = next;
        book.lock = Lock {
            compact,
            hide_name,
            weather,
            battery,
            utc,
            message,
        };
        Some(book)
    }

    pub fn load() -> io::Result<Self> {
        let path = directory()
            .ok_or_else(|| io::Error::other("no config directory"))?
            .join("spaces.json");
        match fs::metadata(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Ok(m) if m.is_file() && m.len() <= 65536 => Self::parse(&fs::read_to_string(path)?)
                .ok_or_else(|| io::Error::other("invalid mode configuration")),
            _ => Err(io::Error::other("cannot read mode configuration")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn study_and_gaming_keep_distinct_assignments_and_docks() {
        let mut b = Book::default();
        let id = b.create("Estudio", 1).unwrap();
        b.assignments.insert(0, id);
        b.assignments.insert(1, 3);
        b.modes[3].private_dock = true;
        b.lock.weather = true;
        b.lock.message = "Vuelvo en cinco minutos".into();
        assert_eq!(b.assigned(1).dock(), 0);
        b.modes[2].private_dock = true;
        let mut saved = Book::parse(&b.encode()).unwrap();
        assert_eq!(saved, b);
        assert_ne!(saved.assigned(0).file(), saved.assigned(1).file());
        assert_ne!(saved.assigned(0).dock(), saved.assigned(1).dock());
        assert_eq!(saved.assigned(2).dock(), 0);
        saved.remove(id);
        assert_eq!(saved.assigned(0).id, 1);
        assert_ne!(saved.create("Estudio", 0), Some(id));
        assert_eq!(Book::parse(&saved.encode()), Some(saved));
    }
    #[test]
    fn two_modes_from_one_template_can_share_or_separate_their_pins() {
        let mut book = Book::default();
        let a = book.create("Estudio", 1).unwrap();
        let b = book.create("Clase", 1).unwrap();
        book.assignments.insert(0, a);
        book.assignments.insert(1, b);
        assert_ne!(book.assigned(0).file(), book.assigned(1).file());
        assert_eq!(book.assigned(0).dock(), book.assigned(1).dock());
        book.modes[3].private_dock = true;
        let saved = Book::parse(&book.encode()).unwrap();
        assert_eq!(saved.assigned(0).dock(), a);
        assert_eq!(saved.assigned(1).dock(), 0);
        assert_eq!(saved.assigned(1).id, b);
    }

    #[test]
    fn invalid_modes_and_future_formats_are_not_silently_overwritten() {
        let mut b = Book::default();
        for name in ["", "  ", "jUego", "x\ny"] {
            assert!(b.create(name, 1).is_none())
        }
        assert!(b.create("Estudio", 42).is_none());
        assert!(Book::parse("[]").is_none());
        b.assignments.insert(0, 77);
        assert!(Book::parse(&b.encode()).is_none());
    }
}
