// SPDX-License-Identifier: GPL-3.0-or-later
//! Choosing files for another program: Archivador's folders, places and views, with a bar below
//! to say which file, of what kind, and yes or no. The question comes from the portal service and
//! the answer goes back to it, both as JSON.

use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use archivador_core::chooser::{self, Filter, LastFolders};
use archivador_core::entry::Entry;
use archivador_core::names;
use egui::{Context, Ui};
use gio::prelude::*;
use nodalia_theme::creator;
use nodalix_nui::theme::Look;
use nodalix_nui::{forms, widgets};
use serde::{Deserialize, Serialize};

use crate::i18n::tr;
use crate::pane::{Pane, Shows};
use crate::system;

/// What is being asked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Open { multiple: bool, directory: bool },
    Save { name: String },
    SaveFiles { names: Vec<String> },
}

/// A question the program adds to the dialog: a list to pick one from, or a yes or no when the
/// list is empty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub id: String,
    pub label: String,
    pub options: Vec<(String, String)>,
    pub initial: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub app_id: String,
    /// The window asking, as `wayland:…` or `x11:…`.
    pub parent: String,
    pub title: String,
    pub kind: Kind,
    pub accept_label: Option<String>,
    pub modal: bool,
    pub filters: Vec<Filter>,
    pub current_filter: Option<usize>,
    pub choices: Vec<Choice>,
    /// A path, as its bytes: a file name need not be text.
    pub folder: Option<Vec<u8>>,
}

/// What the person said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answer {
    Chosen {
        /// Paths, as their bytes.
        paths: Vec<Vec<u8>>,
        choices: Vec<(String, String)>,
        /// Which of the question's filters was in use.
        filter: Option<usize>,
    },
    Cancelled,
}

pub fn bytes(path: &Path) -> Vec<u8> {
    path.as_os_str().as_bytes().to_vec()
}

pub fn path(bytes: Vec<u8>) -> PathBuf {
    PathBuf::from(OsString::from_vec(bytes))
}

/// What pressing the button, or opening a file, leads to.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Nothing,
    /// Go into this folder.
    Go(PathBuf),
    /// Ask before writing over this file.
    Replace(PathBuf),
    Chosen(Vec<PathBuf>),
    Cancel,
}

pub struct Chooser {
    pub question: Question,
    filter: usize,
    /// The answer to each of the program's choices.
    values: Vec<String>,
    /// The name typed, when saving.
    pub name: String,
    /// The name field takes the keyboard when it is first drawn.
    fresh: bool,
    /// The selection the name was last taken from.
    proposed: Option<PathBuf>,
}

fn last_folders_file() -> PathBuf {
    glib::user_config_dir()
        .join("nodalix")
        .join("archivador-chooser.json")
}

fn last_folders() -> LastFolders {
    std::fs::read_to_string(last_folders_file())
        .map(|t| LastFolders::parse(&t))
        .unwrap_or_default()
}

fn remember(app_id: &str, folder: &Path) {
    let mut last = last_folders();
    last.set(app_id, folder.to_path_buf());
    let file = last_folders_file();
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(file, last.to_text());
}

/// Whether to start in `folder`: a remote one is taken at its word, as reading it says if it is
/// not there.
fn usable(folder: &Path) -> bool {
    folder.is_absolute() && (system::is_remote(folder) || folder.is_dir())
}

/// Puts the files opened among the recent ones, as the desktop's own chooser does.
fn add_recent(paths: &[PathBuf]) {
    let list = system::recent_list();
    let mut file = glib::BookmarkFile::new();
    // A list that is not there yet starts empty.
    let _ = file.load_from_file(&list);
    let now = glib::DateTime::now_utc().ok();
    for path in paths.iter().filter(|p| !p.is_dir()) {
        let uri = gio::File::for_path(path).uri();
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
        let kind = crate::thumbs::content_type(name.as_deref().unwrap_or_default());
        file.set_mime_type(&uri, &kind);
        file.add_application(&uri, Some("Archivador"), Some("nodalix-archivador %u"));
        if let Some(now) = &now {
            file.set_modified_date_time(&uri, now);
        }
    }
    if let Some(dir) = list.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(error) = file.to_file(&list) {
        eprintln!("archivador: {error}");
    }
}

impl Chooser {
    pub fn new(question: Question) -> Self {
        let filter = question
            .current_filter
            .filter(|&f| f < question.filters.len())
            .unwrap_or(0);
        let values = question
            .choices
            .iter()
            .map(|c| {
                if c.options.is_empty() {
                    (c.initial == "true").to_string()
                } else {
                    c.options
                        .iter()
                        .find(|(id, _)| *id == c.initial)
                        .or_else(|| c.options.first())
                        .map(|(id, _)| id.clone())
                        .unwrap_or_default()
                }
            })
            .collect();
        let name = match &question.kind {
            Kind::Save { name } => name.clone(),
            _ => String::new(),
        };
        Self {
            question,
            filter,
            values,
            name,
            fresh: true,
            proposed: None,
        }
    }

    pub fn title(&self) -> String {
        if !self.question.title.is_empty() {
            return self.question.title.clone();
        }
        tr(match self.question.kind {
            Kind::Open {
                directory: true, ..
            } => "Select a folder",
            Kind::Open { multiple: true, .. } => "Open files",
            Kind::Open { .. } => "Open a file",
            Kind::Save { .. } => "Save a file",
            Kind::SaveFiles { .. } => "Save files",
        })
        .to_owned()
    }

    /// Where the dialog opens: what was asked for, else where this program was last, else home.
    pub fn start(&self) -> PathBuf {
        self.question
            .folder
            .clone()
            .map(path)
            .filter(|f| usable(f))
            .or_else(|| {
                last_folders()
                    .get(&self.question.app_id)
                    .map(PathBuf::from)
                    .filter(|f| usable(f))
            })
            .unwrap_or_else(system::home)
    }

    pub fn multiple(&self) -> bool {
        matches!(self.question.kind, Kind::Open { multiple: true, .. })
    }

    fn folders_only(&self) -> bool {
        matches!(
            self.question.kind,
            Kind::Open {
                directory: true,
                ..
            } | Kind::SaveFiles { .. }
        )
    }

    /// Which files the list shows.
    pub fn shows(&self) -> Shows {
        let folders_only = self.folders_only();
        let filter: Option<Filter> = self.question.filters.get(self.filter).cloned();
        Rc::new(move |entry: &Entry| {
            if entry.is_dir {
                return true;
            }
            if folders_only {
                return false;
            }
            filter.as_ref().is_none_or(|f| {
                f.shows(&entry.name, |mime| {
                    let kind = crate::thumbs::content_type(&entry.name);
                    gio::content_type_is_a(&kind, mime)
                })
            })
        })
    }

    /// The name typed, if a file can be given it.
    fn typed(&self) -> Option<&str> {
        names::validate(&self.name)
            .is_ok()
            .then_some(self.name.as_str())
    }

    /// Picking a file in a save dialog proposes its name.
    pub fn follow(&mut self, pane: &Pane) {
        if !matches!(self.question.kind, Kind::Save { .. }) {
            return;
        }
        let selected = pane.selected();
        let file = match selected.as_slice() {
            [file] if !file.is_dir => Some(file),
            _ => None,
        };
        let path = file.map(|f| f.path.clone());
        if path != self.proposed {
            self.proposed = path;
            if let Some(file) = file {
                self.name = file.name.clone();
            }
        }
    }

    /// Whether the main button does something.
    pub fn ready(&self, pane: &Pane) -> bool {
        if pane.is_in_trash() {
            return false;
        }
        let folder = pane.is_ready_folder() && !system::is_recent(pane.dir());
        match self.question.kind {
            Kind::Open {
                directory: false, ..
            } => {
                let selected = pane.selected();
                selected.iter().any(|e| !e.is_dir) || selected.len() == 1
            }
            Kind::Open {
                directory: true, ..
            }
            | Kind::SaveFiles { .. } => pane.selected().iter().any(|e| e.is_dir) || folder,
            Kind::Save { .. } => pane.is_ready_folder() && self.typed().is_some(),
        }
    }

    /// The main button, and Enter in the name field.
    pub fn accept(&self, pane: &Pane) -> Outcome {
        if !self.ready(pane) {
            return Outcome::Nothing;
        }
        let dir = pane.dir().to_path_buf();
        match &self.question.kind {
            Kind::Open {
                directory: false,
                multiple,
            } => {
                let selected = pane.selected();
                let mut files: Vec<PathBuf> = selected
                    .iter()
                    .filter(|e| !e.is_dir)
                    .map(|e| e.path.clone())
                    .collect();
                if !*multiple {
                    files.truncate(1);
                }
                if !files.is_empty() {
                    Outcome::Chosen(files)
                } else if let Some(folder) = selected.first() {
                    Outcome::Go(folder.path.clone())
                } else {
                    Outcome::Nothing
                }
            }
            Kind::Open {
                directory: true,
                multiple,
            } => {
                let mut folders: Vec<PathBuf> = pane
                    .selected()
                    .into_iter()
                    .filter(|e| e.is_dir)
                    .map(|e| e.path)
                    .collect();
                if folders.is_empty() {
                    folders.push(dir);
                }
                if !*multiple {
                    folders.truncate(1);
                }
                Outcome::Chosen(folders)
            }
            Kind::SaveFiles { names } => {
                let folder = pane
                    .selected()
                    .into_iter()
                    .find(|e| e.is_dir)
                    .map_or(dir, |e| e.path);
                Outcome::Chosen(chooser::save_all_targets(&folder, names))
            }
            Kind::Save { .. } => {
                let Some(name) = self.typed() else {
                    return Outcome::Nothing;
                };
                let Ok(target) = chooser::save_target(&dir, name) else {
                    return Outcome::Nothing;
                };
                match pane.entry_named(name) {
                    Some(entry) if entry.is_dir => Outcome::Go(entry.path.clone()),
                    Some(_) => Outcome::Replace(target),
                    None => Outcome::Chosen(vec![target]),
                }
            }
        }
    }

    /// A file was opened in the list, with a double click or Enter.
    pub fn opened(&mut self, file: &Entry, pane: &Pane) -> Outcome {
        match self.question.kind {
            Kind::Open {
                directory: false,
                multiple,
            } => {
                // Opening one of several selected files opens them all.
                let selected: Vec<PathBuf> = pane
                    .selected()
                    .into_iter()
                    .filter(|e| !e.is_dir)
                    .map(|e| e.path)
                    .collect();
                if multiple && selected.contains(&file.path) {
                    Outcome::Chosen(selected)
                } else {
                    Outcome::Chosen(vec![file.path.clone()])
                }
            }
            Kind::Save { .. } => {
                self.name = file.name.clone();
                self.accept(pane)
            }
            _ => Outcome::Nothing,
        }
    }

    /// The answer to give for these files, remembering where they are.
    pub fn answer(&self, paths: &[PathBuf], pane: &Pane) -> Answer {
        let folder = if pane.is_ready_folder() {
            Some(pane.dir().to_path_buf())
        } else {
            paths.first().and_then(|p| p.parent()).map(PathBuf::from)
        };
        if let Some(folder) = folder {
            remember(&self.question.app_id, &folder);
        }
        if matches!(self.question.kind, Kind::Open { .. }) {
            add_recent(paths);
        }
        Answer::Chosen {
            paths: paths.iter().map(|p| bytes(p)).collect(),
            choices: self
                .question
                .choices
                .iter()
                .zip(&self.values)
                .map(|(c, v)| (c.id.clone(), v.clone()))
                .collect(),
            filter: (!self.question.filters.is_empty()).then_some(self.filter),
        }
    }

    /// Draws the bar at the foot. Also says when the kind of file shown changed.
    pub fn bar(&mut self, ui: &mut Ui, look: &Look, pane: &Pane) -> (Outcome, bool) {
        let mut outcome = Outcome::Nothing;
        let mut refilter = false;
        let ctx: Context = ui.ctx().clone();
        if matches!(self.question.kind, Kind::Save { .. }) {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(tr("Name")).color(look.ink()));
                let field = forms::field(ui, look, &mut self.name, tr("Name"), 1);
                if std::mem::take(&mut self.fresh) {
                    field.request_focus();
                    // The name without its extension, so typing replaces only that.
                    let stem = match self.name.rfind('.') {
                        Some(i) if i > 0 => self.name[..i].chars().count(),
                        _ => self.name.chars().count(),
                    };
                    let mut state =
                        egui::text_edit::TextEditState::load(&ctx, field.id).unwrap_or_default();
                    state
                        .cursor
                        .set_char_range(Some(egui::text::CCursorRange::two(
                            egui::text::CCursor::new(0),
                            egui::text::CCursor::new(stem),
                        )));
                    state.store(&ctx, field.id);
                }
                if forms::enter(ui, &field) && field.lost_focus() {
                    outcome = self.accept(pane);
                }
            });
            ui.add_space(8.0);
        }
        ui.horizontal(|ui| {
            if !self.question.filters.is_empty() {
                let before = self.filter;
                egui::ComboBox::from_id_salt("kind of file")
                    .selected_text(&self.question.filters[self.filter].name)
                    .show_ui(ui, |ui| {
                        for (at, filter) in self.question.filters.iter().enumerate() {
                            ui.selectable_value(&mut self.filter, at, &filter.name);
                        }
                    })
                    .response
                    .on_hover_text(tr("Kind of file"));
                refilter = before != self.filter;
            }
            for (choice, value) in self.question.choices.iter().zip(&mut self.values) {
                if choice.options.is_empty() {
                    let mut on = value == "true";
                    if widgets::switch(ui, look, &mut on, &choice.label).changed() {
                        *value = on.to_string();
                    }
                    ui.label(&choice.label);
                } else {
                    ui.label(&choice.label);
                    let shown = choice
                        .options
                        .iter()
                        .find(|(id, _)| id == value)
                        .map_or(value.as_str(), |(_, label)| label.as_str())
                        .to_owned();
                    egui::ComboBox::from_id_salt(("choice", &choice.id))
                        .selected_text(shown)
                        .show_ui(ui, |ui| {
                            for (id, label) in &choice.options {
                                ui.selectable_value(value, id.clone(), label);
                            }
                        });
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let shared = look.shared();
                let label = self.question.accept_label.as_deref().map_or_else(
                    || {
                        tr(match self.question.kind {
                            Kind::Open {
                                directory: true, ..
                            } => "Select",
                            Kind::Open { .. } => "Open",
                            Kind::Save { .. } | Kind::SaveFiles { .. } => "Save",
                        })
                        .to_owned()
                    },
                    chooser::label,
                );
                if creator::primary_button(ui, &shared, &label, self.ready(pane)).clicked() {
                    outcome = self.accept(pane);
                }
                if creator::secondary_button(ui, &shared, tr("Cancel"), true).clicked() {
                    outcome = Outcome::Cancel;
                }
            });
        });
        (outcome, refilter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pane::tests::{wait, Scratch};
    use archivador_core::settings::Settings;

    fn question(kind: Kind) -> Question {
        Question {
            app_id: "org.example.App".into(),
            parent: String::new(),
            title: String::new(),
            kind,
            accept_label: None,
            modal: true,
            filters: Vec::new(),
            current_filter: None,
            choices: vec![Choice {
                id: "wrap".into(),
                label: "Wrap".into(),
                options: Vec::new(),
                initial: "true".into(),
            }],
            folder: None,
        }
    }

    fn pane(dir: &Path, chooser: &Chooser) -> Pane {
        let mut pane = Pane::new(
            1,
            Context::default(),
            Settings::default(),
            dir.to_path_buf(),
        );
        pane.shows = Some(chooser.shows());
        wait(&mut pane, |p| !p.rows().is_empty());
        pane
    }

    #[test]
    fn saving_over_a_file_asks_and_a_folder_of_that_name_is_entered() {
        let scratch = Scratch::new("save");
        let there = scratch.file("report.odt", "");
        scratch.file("sub/inside", "");
        let mut chooser = Chooser::new(question(Kind::Save {
            name: "report.odt".into(),
        }));
        let pane = pane(&scratch.0, &chooser);
        assert_eq!(chooser.accept(&pane), Outcome::Replace(there));
        chooser.name = "sub".into();
        assert_eq!(chooser.accept(&pane), Outcome::Go(scratch.0.join("sub")));
        chooser.name = "new.odt".into();
        assert_eq!(
            chooser.accept(&pane),
            Outcome::Chosen(vec![scratch.0.join("new.odt")])
        );
        chooser.name = "a/b".into();
        assert_eq!(chooser.accept(&pane), Outcome::Nothing);
    }

    #[test]
    fn a_folder_is_chosen_and_files_are_not_shown() {
        let scratch = Scratch::new("folders");
        scratch.file("file.txt", "");
        scratch.file("sub/inside", "");
        let chooser = Chooser::new(question(Kind::Open {
            multiple: false,
            directory: true,
        }));
        let pane = pane(&scratch.0, &chooser);
        assert_eq!(pane.rows().len(), 1);
        assert_eq!(
            chooser.accept(&pane),
            Outcome::Chosen(vec![scratch.0.clone()])
        );
    }

    #[test]
    fn a_question_and_its_answer_cross_as_json_whatever_the_names() {
        let mut asked = question(Kind::SaveFiles {
            names: vec!["a".into()],
        });
        asked.folder = Some(b"/tmp/\xff".to_vec());
        let text = serde_json::to_string(&asked).expect("json");
        assert_eq!(
            serde_json::from_str::<Question>(&text).expect("back"),
            asked
        );
        let answer = Answer::Chosen {
            paths: vec![b"/tmp/\xff/a".to_vec()],
            choices: vec![("wrap".into(), "true".into())],
            filter: None,
        };
        let text = serde_json::to_string(&answer).expect("json");
        assert_eq!(serde_json::from_str::<Answer>(&text).expect("back"), answer);
    }
}
