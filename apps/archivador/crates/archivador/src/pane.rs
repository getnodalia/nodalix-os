// SPDX-License-Identifier: GPL-3.0-or-later
//! A folder as a pane of a window: where it is, what it lists, what is selected in it, and how it
//! is searched. Nothing here draws.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use archivador_core::entry::{self, Entry, SortKey};
use archivador_core::history::History;
use archivador_core::ops::Progress;
use archivador_core::settings::{Settings, View};
use archivador_core::{recent, search};
use egui::Context;

use crate::i18n::{chosen, fmt, found, items, tr};
use crate::selection::Selection;
use crate::system;

/// More search results than this are not worth listing: the search needs more letters.
const MOST: usize = 1000;
/// A folder that is read sooner than this never says that it is loading.
pub const WORTH_SAYING: Duration = Duration::from_millis(150);

/// A file as the views show it.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub entry: Entry,
    /// Where a search found it, when that is below the folder that is open.
    pub place: String,
}

/// What to say in place of the files when there are none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Empty {
    /// Still reading, and not long enough to say so.
    Quiet,
    Loading,
    Error(String),
    Searching,
    NothingFound,
    Trash,
    LoadingRecent,
    NoRecent,
    Folder,
}

struct Reading {
    dir: PathBuf,
    since: Instant,
    done: mpsc::Receiver<std::io::Result<Vec<Entry>>>,
    slow: bool,
}

struct Searching {
    progress: Arc<Progress>,
    done: mpsc::Receiver<search::Found>,
}

/// Which entries a chooser shows: the kind of file the program asked for.
pub type Shows = Rc<dyn Fn(&Entry) -> bool>;

pub struct Pane {
    pub id: u64,
    ctx: Context,
    history: History,
    pub settings: Settings,
    entries: Vec<Entry>,
    /// The folder that `entries` were read from, to keep them while it is read again.
    entries_of: Option<PathBuf>,
    rows: Vec<Row>,
    pub selection: Selection,
    /// Files to select once the folder has been read.
    select: Vec<PathBuf>,
    reading: Option<Reading>,
    /// The folder changed while it was being read.
    stale: bool,
    error: Option<String>,
    /// The search text, and whether its bar is shown.
    pub search: String,
    pub search_open: bool,
    /// Whether the search looks into the folders below.
    pub search_below: bool,
    searched: (String, bool),
    found: Option<search::Found>,
    searching: Option<Searching>,
    /// A row to bring into view at the next frame.
    pub reveal: Option<usize>,
    /// The path being typed, while the address bar is a field.
    pub location: Option<String>,
    pub shows: Option<Shows>,
}

impl Pane {
    pub fn new(id: u64, ctx: Context, settings: Settings, start: PathBuf) -> Self {
        let mut pane = Self {
            id,
            ctx,
            history: History::new(start),
            settings,
            entries: Vec::new(),
            entries_of: None,
            rows: Vec::new(),
            selection: Selection::default(),
            select: Vec::new(),
            reading: None,
            stale: false,
            error: None,
            search: String::new(),
            search_open: false,
            search_below: false,
            searched: (String::new(), false),
            found: None,
            searching: None,
            reveal: None,
            location: None,
            shows: None,
        };
        pane.load();
        pane
    }

    pub fn dir(&self) -> &Path {
        self.history.current()
    }

    pub fn title(&self) -> String {
        system::title_of(self.dir())
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn can_go_back(&self) -> bool {
        self.history.can_go_back()
    }

    pub fn can_go_forward(&self) -> bool {
        self.history.can_go_forward()
    }

    /// The folder above, when there is one to go to.
    pub fn parent(&self) -> Option<PathBuf> {
        self.history
            .parent()
            .filter(|_| !system::is_virtual(self.dir()))
    }

    pub fn is_in_trash(&self) -> bool {
        system::is_trash(self.dir())
    }

    pub fn is_virtual(&self) -> bool {
        system::is_virtual(self.dir())
    }

    /// Whether files can be written here: a folder on disk that has been read.
    pub fn is_ready_folder(&self) -> bool {
        !self.is_virtual() && !self.is_loading() && self.error.is_none()
    }

    pub(crate) fn is_loading(&self) -> bool {
        self.reading.is_some() && self.entries_of.as_deref() != Some(self.dir())
    }

    /// Reading or searching a place that may take long, which the header says with a spinner.
    pub fn is_busy(&self) -> bool {
        self.searching.is_some() || self.reading.as_ref().is_some_and(|r| r.slow)
    }

    pub fn entry_named(&self, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.name == name)
    }

    pub fn selected(&self) -> Vec<Entry> {
        self.rows
            .iter()
            .filter(|r| self.selection.contains(&r.entry.path))
            .map(|r| r.entry.clone())
            .collect()
    }

    pub fn selected_paths(&self) -> Vec<PathBuf> {
        self.rows
            .iter()
            .filter(|r| self.selection.contains(&r.entry.path))
            .map(|r| r.entry.path.clone())
            .collect()
    }

    /// The only thing selected, if it is a folder on disk.
    pub fn selected_folder(&self) -> Option<PathBuf> {
        if self.selection.len() != 1 || self.is_virtual() {
            return None;
        }
        let mut selected = self.selected();
        selected.pop().filter(|e| e.is_dir).map(|e| e.path)
    }

    // ----- going places --------------------------------------------------------------------

    pub fn go_back(&mut self) {
        if self.history.go_back().is_some() {
            self.arrive();
        }
    }

    pub fn go_forward(&mut self) {
        if self.history.go_forward().is_some() {
            self.arrive();
        }
    }

    /// Goes to `path`. `false` when there is no such folder.
    pub fn navigate(&mut self, path: PathBuf) -> bool {
        if !system::is_folder(&path) {
            return false;
        }
        if self.dir() != path {
            self.history.visit(path);
            self.arrive();
        }
        true
    }

    fn arrive(&mut self) {
        self.search_open = false;
        self.location = None;
        self.selection.clear();
        self.load();
    }

    /// Shows the current place from the start.
    fn load(&mut self) {
        self.stop_search();
        self.search.clear();
        self.searched = (String::new(), false);
        self.entries.clear();
        self.entries_of = None;
        self.rows.clear();
        self.reading = None;
        self.stale = false;
        self.error = None;
        self.read();
    }

    /// Reads the folder again, keeping what is selected.
    pub fn reload(&mut self) {
        self.read();
        if self.found.is_some() {
            self.run_search();
        }
    }

    /// Selects these once the folder has been read.
    pub fn select_after_load(&mut self, paths: Vec<PathBuf>) {
        self.select = paths;
        if self.reading.is_none() {
            self.read();
        }
    }

    /// Reads the folder off the main thread: a big one takes a while, one on a disk that was
    /// asleep or on another machine takes seconds, and the window keeps answering meanwhile.
    fn read(&mut self) {
        // A folder that keeps changing while it is read (a download) must still show up: the
        // reading that runs is let finish, and another follows it.
        if self
            .reading
            .as_ref()
            .is_some_and(|r| r.dir == self.history.current())
        {
            self.stale = true;
            return;
        }
        let dir = self.history.current().to_path_buf();
        let slow = !system::is_recent(&dir) && system::is_remote(&dir);
        let (send, done) = mpsc::channel();
        let ctx = self.ctx.clone();
        let (place, sort, descending) = (dir.clone(), self.settings.sort, self.settings.descending);
        let recent_list = system::recent_list();
        let trash = system::is_trash(&dir).then(system::trash);
        std::thread::spawn(move || {
            let entries = if system::is_recent(&place) {
                Ok(recent::load(&recent_list))
            } else {
                let read = match trash {
                    Some(trash) => Ok(trash.entries()),
                    None => entry::read_dir(&place),
                };
                read.map(|mut entries| {
                    // Sorted here, so that the window only has to check that they are.
                    entries.sort_by(|a, b| entry::compare(a, b, sort, descending));
                    entries
                })
            };
            if send.send(entries).is_ok() {
                ctx.request_repaint();
            }
        });
        self.error = None;
        self.stale = false;
        let fresh = self.entries_of.as_deref() != Some(dir.as_path());
        self.reading = Some(Reading {
            dir,
            since: Instant::now(),
            done,
            slow,
        });
        if fresh {
            self.ctx.request_repaint_after(WORTH_SAYING);
        }
    }

    /// Takes what the threads finished. Returns whether the list changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        let answer = self.reading.as_ref().and_then(|r| r.done.try_recv().ok());
        if let Some(answer) = answer {
            let dir = self.reading.take().map(|r| r.dir).unwrap_or_default();
            match answer {
                Ok(entries) => {
                    self.entries = entries;
                    self.entries_of = Some(dir);
                    self.error = None;
                }
                Err(error) => {
                    self.entries.clear();
                    self.entries_of = None;
                    self.error = Some(error.to_string());
                }
            }
            // What is to be selected may only be there in the reading that follows.
            let again = std::mem::take(&mut self.stale);
            let wanted = again.then(|| self.select.clone());
            self.refresh_rows();
            if let Some(wanted) = wanted {
                self.select = wanted;
                self.read();
            }
            changed = true;
        }
        let found = self.searching.as_ref().and_then(|s| s.done.try_recv().ok());
        if let Some(found) = found {
            self.searching = None;
            self.found = Some(found);
            self.refresh_rows();
            changed = true;
        }
        if self.searched != (self.search.clone(), self.search_below) {
            self.searched = (self.search.clone(), self.search_below);
            self.run_search();
            changed = true;
        }
        changed
    }

    /// Fills the list from what was read, with the filter and the sort order applied.
    pub fn refresh_rows(&mut self) {
        let dir = self.history.current().to_path_buf();
        let in_trash = system::is_trash(&dir);
        let hidden = self.settings.show_hidden || in_trash;
        let shows = self.shows.clone();
        let allowed = |e: &&Entry| shows.as_ref().is_none_or(|shows| shows(e));
        let rows: Vec<Row> = match &self.found {
            // A search below the folder keeps its own order: the closest first.
            Some(found) => found
                .entries
                .iter()
                .filter(allowed)
                .map(|e| Row {
                    place: e
                        .path
                        .parent()
                        .and_then(|p| p.strip_prefix(&dir).ok())
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    entry: e.clone(),
                })
                .collect(),
            None => {
                let needle = self.search.to_lowercase();
                let mut shown: Vec<&Entry> = self
                    .entries
                    .iter()
                    .filter(|e| entry::matches(e, hidden, &needle))
                    .filter(allowed)
                    .collect();
                if system::is_recent(&dir) {
                    // The newest visit first, whatever order the folders are kept in.
                    shown.sort_by(|a, b| entry::compare(a, b, SortKey::Modified, true));
                } else {
                    let s = self.settings;
                    shown.sort_by(|a, b| entry::compare(a, b, s.sort, s.descending));
                }
                shown
                    .into_iter()
                    .map(|e| Row {
                        entry: e.clone(),
                        place: String::new(),
                    })
                    .collect()
            }
        };
        self.rows = rows;
        // What is to be selected waits for the files to be there.
        if !self.is_loading() && !self.select.is_empty() {
            let wanted: std::collections::HashSet<PathBuf> =
                std::mem::take(&mut self.select).into_iter().collect();
            let present: Vec<PathBuf> = self
                .rows
                .iter()
                .filter(|r| wanted.contains(&r.entry.path))
                .map(|r| r.entry.path.clone())
                .collect();
            self.reveal = self
                .rows
                .iter()
                .position(|r| wanted.contains(&r.entry.path));
            self.selection.set(present);
        }
        if !self.is_loading() {
            let listed: Vec<&Path> = self.rows.iter().map(|r| r.entry.path.as_path()).collect();
            self.selection.keep(&listed);
        }
    }

    /// Changes a setting and lists the folder by it.
    pub fn change(&mut self, apply: impl FnOnce(&mut Settings)) {
        apply(&mut self.settings);
        self.refresh_rows();
    }

    /// Why the list is empty, when it is.
    pub fn empty(&self) -> Option<Empty> {
        if !self.rows.is_empty() {
            return None;
        }
        let searching = !self.search.is_empty();
        // The columns view shows an empty folder as an empty column.
        if self.settings.view == View::Columns
            && self.error.is_none()
            && !searching
            && !self.is_virtual()
            && !self.is_loading()
        {
            return None;
        }
        let recent = system::is_recent(self.dir());
        Some(if self.is_loading() {
            let slow = self
                .reading
                .as_ref()
                .is_some_and(|r| r.since.elapsed() >= WORTH_SAYING);
            match (recent, slow) {
                (true, _) => Empty::LoadingRecent,
                (false, true) => Empty::Loading,
                (false, false) => Empty::Quiet,
            }
        } else if let Some(error) = &self.error {
            Empty::Error(error.clone())
        } else if searching {
            if self.searching.is_some() {
                Empty::Searching
            } else {
                Empty::NothingFound
            }
        } else if self.is_in_trash() {
            Empty::Trash
        } else if recent {
            Empty::NoRecent
        } else {
            Empty::Folder
        })
    }

    // ----- search --------------------------------------------------------------------------

    /// Stops a search that is running and forgets what it found.
    pub fn stop_search(&mut self) {
        if let Some(running) = self.searching.take() {
            running.progress.cancel();
        }
        self.found = None;
    }

    /// Closes the search bar and shows the whole folder again.
    pub fn close_search(&mut self) {
        self.search_open = false;
        if !self.search.is_empty() {
            self.search.clear();
            self.searched = (String::new(), self.search_below);
            self.stop_search();
            self.refresh_rows();
        }
    }

    fn run_search(&mut self) {
        let needle = self.search.clone();
        if needle.is_empty() || !self.search_below || self.is_virtual() {
            self.stop_search();
            self.refresh_rows();
            return;
        }
        if let Some(running) = self.searching.take() {
            running.progress.cancel();
        }
        let progress = Arc::new(Progress::default());
        let (send, done) = mpsc::channel();
        let (dir, hidden, ctx, theirs) = (
            self.dir().to_path_buf(),
            self.settings.show_hidden,
            self.ctx.clone(),
            progress.clone(),
        );
        std::thread::spawn(move || {
            let found = search::find(&dir, &needle, hidden, MOST, &theirs);
            if !theirs.is_cancelled() && send.send(found).is_ok() {
                ctx.request_repaint();
            }
        });
        self.searching = Some(Searching { progress, done });
        // Until the results come, what was found before (or nothing) stays on screen.
        self.found.get_or_insert_with(Default::default);
        self.refresh_rows();
    }

    /// The line under the files: how many there are, or what is selected.
    pub fn status(&self) -> String {
        let selected = self.selected();
        if selected.is_empty() {
            let total = self.rows.len();
            if self.search.is_empty() {
                items(total)
            } else if self.found.as_ref().is_some_and(|f| f.more) {
                fmt("The first {}", &items(total))
            } else {
                found(total)
            }
        } else {
            let bytes: u64 = selected.iter().filter(|e| !e.is_dir).map(|e| e.size).sum();
            let mut text = chosen(selected.len());
            if bytes > 0 {
                text = format!("{text} · {}", archivador_core::format::size(bytes));
            }
            text
        }
    }

    /// The words and the icon of an empty list.
    pub fn empty_words(empty: &Empty) -> Option<(&'static str, String)> {
        let words = |icon, text: &'static str| Some((icon, tr(text).to_owned()));
        match empty {
            Empty::Quiet => None,
            Empty::Loading => words("folder", "Loading…"),
            Empty::Error(error) => Some((
                "warning",
                format!("{}\n{error}", tr("Can't open this folder")),
            )),
            Empty::Searching => words("search", "Searching…"),
            Empty::NothingFound => words("search", "Nothing matches your search"),
            Empty::Trash => words("delete", "The trash is empty"),
            Empty::LoadingRecent => words("clock", "Loading recent files…"),
            Empty::NoRecent => words("clock", "No recent files"),
            Empty::Folder => words("folder", "This folder is empty"),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use archivador_core::settings::Settings;

    /// A folder for a test, removed when it goes.
    pub struct Scratch(pub PathBuf);

    impl Scratch {
        pub fn new(name: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("nodalix-archivador-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("a folder");
            Self(dir)
        }

        pub fn file(&self, name: &str, content: &str) -> PathBuf {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("folders");
            std::fs::write(&path, content).expect("a file");
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Polls until `done`, as the window does frame after frame.
    pub fn wait(pane: &mut Pane, done: impl Fn(&Pane) -> bool) {
        let started = Instant::now();
        loop {
            pane.poll();
            if done(pane) {
                return;
            }
            assert!(started.elapsed() < Duration::from_secs(5), "too long");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn names(pane: &Pane) -> Vec<String> {
        pane.rows().iter().map(|r| r.entry.name.clone()).collect()
    }

    fn pane(dir: &Path) -> Pane {
        Pane::new(
            1,
            Context::default(),
            Settings::default(),
            dir.to_path_buf(),
        )
    }

    #[test]
    fn a_folder_is_read_sorted_and_hidden_files_stay_hidden() {
        let scratch = Scratch::new("read");
        scratch.file("b.txt", "bb");
        scratch.file("a.txt", "a");
        scratch.file(".hidden", "");
        scratch.file("folder/inside.txt", "");
        let mut pane = pane(&scratch.0);
        assert!(pane.is_loading());
        wait(&mut pane, |p| !p.rows().is_empty());
        assert!(!pane.is_loading());
        assert_eq!(names(&pane), ["folder", "a.txt", "b.txt"]);
        pane.change(|s| s.show_hidden = true);
        assert!(names(&pane).contains(&".hidden".to_owned()));
    }

    #[test]
    fn what_was_asked_for_is_selected_once_it_is_there_and_kept_through_a_reload() {
        let scratch = Scratch::new("select");
        let wanted = scratch.file("b.txt", "");
        scratch.file("a.txt", "");
        let mut pane = pane(&scratch.0);
        pane.select_after_load(vec![wanted.clone()]);
        wait(&mut pane, |p| !p.rows().is_empty());
        assert_eq!(pane.selected_paths(), std::slice::from_ref(&wanted));
        assert_eq!(pane.reveal, Some(1));
        scratch.file("0.txt", "");
        pane.reload();
        wait(&mut pane, |p| p.rows().len() == 3);
        assert_eq!(pane.selected_paths(), [wanted]);
    }

    #[test]
    fn searching_narrows_and_in_subfolders_looks_below() {
        let scratch = Scratch::new("search");
        scratch.file("notes.txt", "");
        scratch.file("other.txt", "");
        scratch.file("deep/more notes.md", "");
        let mut pane = pane(&scratch.0);
        wait(&mut pane, |p| !p.rows().is_empty());
        pane.search = "notes".into();
        pane.poll();
        assert_eq!(names(&pane), ["notes.txt"]);
        pane.search_below = true;
        wait(&mut pane, |p| p.rows().len() == 2);
        assert!(pane.rows().iter().any(|r| r.place == "deep"));
        pane.close_search();
        assert_eq!(pane.rows().len(), 3);
    }

    #[test]
    fn a_folder_that_is_gone_says_so_and_a_file_is_not_a_place() {
        let scratch = Scratch::new("gone");
        let file = scratch.file("a.txt", "");
        let mut pane = pane(&scratch.0);
        wait(&mut pane, |p| !p.rows().is_empty());
        assert!(!pane.navigate(file));
        std::fs::remove_dir_all(&scratch.0).expect("removed");
        pane.reload();
        wait(&mut pane, |p| matches!(p.empty(), Some(Empty::Error(_))));
    }
}
