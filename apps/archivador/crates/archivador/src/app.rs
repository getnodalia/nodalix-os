// SPDX-License-Identifier: GPL-3.0-or-later
//! Archivador's window: its tabs, one folder in each or two side by side, the places beside them
//! and the cards over them. Also the file chooser, which is the same window with a bar below.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use archivador_core::clipboard::{Clipboard, Mode};
use archivador_core::entry::Entry;
use archivador_core::settings::{Appearance, Settings, View};
use archivador_core::{bookmarks, names, ops, places, servers, tabs};
use egui::{
    pos2, vec2, Align2, Context, CornerRadius, Id, Key, Modifiers, Pos2, Rect, Ui, UiBuilder,
};
use nodalix_nui::dialogs::{Answer as Said, Dialog, Dialogs};
use nodalix_nui::theme::Look;
use nodalix_nui::window::{self, GAP};
use nodalix_nui::{accel, widgets, Screen, Shell};
use serde::{Deserialize, Serialize};

use crate::actions::{self, Act, Can};
use crate::choose::{self, Chooser, Outcome, Question};
use crate::giothread::{self, Device, Gio};
use crate::i18n::{fmt, items, tr, SECTIONS};
use crate::icons::Icons;
use crate::ops::{name_of, Jobs};
use crate::pane::Pane;
use crate::platform::{self, Platform};
use crate::sheets::{self, Done, Naming, Sheet};
use crate::sidebar::{self, Places, Side};
use crate::system;
use crate::thumbs::Thumbs;
use crate::views::{self, Ev, Listings, Target};

const SIDEBAR: f32 = 220.0;
const STRIP: f32 = 36.0;
const STATUS: f32 = 26.0;
/// How long a folder is held over while dragging before it opens.
const SPRING: f64 = 0.7;
/// Changes on disk are read this long after they stop.
const SETTLE: f64 = 0.25;

/// What a window is started with.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Launch {
    /// The folder to show, as its bytes; home when there is none.
    pub folder: Option<Vec<u8>>,
    /// Files to select in it.
    pub select: Vec<Vec<u8>>,
    /// Show the information of what is selected.
    pub properties: bool,
    /// Choose files for another program instead of managing them.
    pub choose: Option<Question>,
}

/// What a yes-or-no question was about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    DeleteForever,
    EmptyTrash,
    Replace,
}

struct Tab {
    panes: Vec<Pane>,
    active: usize,
}

impl Tab {
    fn pane(&self) -> &Pane {
        &self.panes[self.active.min(self.panes.len() - 1)]
    }

    fn pane_mut(&mut self) -> &mut Pane {
        let at = self.active.min(self.panes.len() - 1);
        &mut self.panes[at]
    }
}

struct Menu {
    at: Pos2,
    sections: Vec<Vec<actions::Line>>,
    /// Which menu this is, so that each opens fresh.
    turn: u64,
    /// The frame it opened in.
    opened: u64,
}

struct Drag {
    paths: Vec<PathBuf>,
}

pub struct Archivador {
    tabs: Vec<Tab>,
    current: usize,
    settings: Settings,
    next_id: u64,
    jobs: Jobs,
    gio: Gio,
    platform: Platform,
    icons: Icons,
    thumbs: Option<Thumbs>,
    listings: Listings,
    devices: Vec<Device>,
    places: Places,
    dialogs: Dialogs<Asked>,
    /// The files a yes-or-no question is about.
    pending: Vec<PathBuf>,
    sheet: Option<Sheet>,
    turn: u64,
    toast: Option<(String, f64)>,
    menu: Option<Menu>,
    drag: Option<Drag>,
    /// Where a paste goes once the files have come.
    paste_into: Option<PathBuf>,
    /// The folder a drag is held over, and since when.
    spring: Option<(PathBuf, f64)>,
    watched: Vec<PathBuf>,
    reload_at: Option<f64>,
    /// Mounts and the like that are running.
    busy: u32,
    closing: bool,
    chooser: Option<Chooser>,
    /// A folder whose picture is being chosen.
    picture_for: Option<PathBuf>,
    /// Properties are asked for once the files are selected.
    show_properties: bool,
    ask_empty_for: Option<u64>,
}

impl Archivador {
    /// The window of the program, on the real desktop.
    pub fn new(shell: &mut Shell) -> Self {
        let gio = Gio::start(shell.ctx.clone());
        let mut this = Self::with(gio, system::load_settings());
        this.apply_appearance(shell);
        this.places.load();
        this
    }

    fn with(gio: Gio, settings: Settings) -> Self {
        Self {
            tabs: Vec::new(),
            current: 0,
            settings,
            next_id: 0,
            jobs: Jobs::default(),
            gio,
            platform: Platform::default(),
            icons: Icons::default(),
            thumbs: None,
            listings: Listings::default(),
            devices: Vec::new(),
            places: Places::default(),
            dialogs: Dialogs::default(),
            pending: Vec::new(),
            sheet: None,
            turn: 0,
            toast: None,
            menu: None,
            drag: None,
            paste_into: None,
            spring: None,
            watched: Vec::new(),
            reload_at: None,
            busy: 0,
            closing: false,
            chooser: None,
            picture_for: None,
            show_properties: false,
            ask_empty_for: None,
        }
    }

    fn apply_appearance(&self, shell: &mut Shell) {
        let dark = match self.settings.appearance {
            Appearance::System => None,
            Appearance::Light => Some(false),
            Appearance::Dark => Some(true),
        };
        shell.look.force_dark(&shell.ctx, dark);
    }

    // ----- what is where -------------------------------------------------------------------

    fn pane(&self) -> Option<&Pane> {
        self.tabs.get(self.current).map(Tab::pane)
    }

    fn pane_mut(&mut self) -> Option<&mut Pane> {
        self.tabs.get_mut(self.current).map(Tab::pane_mut)
    }

    fn new_pane(&mut self, ctx: &Context, start: PathBuf) -> Pane {
        self.next_id += 1;
        let mut pane = Pane::new(self.next_id, ctx.clone(), self.settings, start);
        if let Some(chooser) = &self.chooser {
            pane.shows = Some(chooser.shows());
        }
        pane
    }

    fn add_tab(&mut self, ctx: &Context, start: PathBuf) {
        let pane = self.new_pane(ctx, start);
        let at = if self.tabs.is_empty() {
            0
        } else {
            self.current + 1
        };
        self.tabs.insert(
            at,
            Tab {
                panes: vec![pane],
                active: 0,
            },
        );
        self.current = at;
    }

    fn close_tab(&mut self, ctx: &Context, at: usize) {
        if self.tabs.len() <= 1 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if at >= self.tabs.len() {
            return;
        }
        self.current = tabs::after_close(self.tabs.len(), at, self.current);
        self.tabs.remove(at);
    }

    fn toggle_split(&mut self, ctx: &Context) {
        let Some(tab) = self.tabs.get(self.current) else {
            return;
        };
        if tab.panes.len() > 1 {
            let tab = &mut self.tabs[self.current];
            let keep = tab.active;
            let kept = tab.panes.swap_remove(keep);
            tab.panes = vec![kept];
            tab.active = 0;
        } else {
            let dir = tab.pane().dir().to_path_buf();
            let pane = self.new_pane(ctx, dir);
            let tab = &mut self.tabs[self.current];
            tab.panes.push(pane);
            tab.active = 1;
        }
    }

    fn say(&mut self, ctx: &Context, text: impl Into<String>) {
        self.toast = Some((text.into(), ctx.input(|i| i.time)));
        ctx.request_repaint();
    }

    fn open_sheet(&mut self, sheet: Sheet) {
        self.turn += 1;
        self.sheet = Some(sheet);
    }

    /// Settings are the same for every folder that is open.
    fn change_settings(&mut self, shell: &mut Shell, settings: Settings) {
        self.settings = settings;
        system::save_settings(&settings);
        for pane in self.tabs.iter_mut().flat_map(|t| &mut t.panes) {
            pane.change(|s| *s = settings);
        }
        self.listings.forget();
        self.apply_appearance(shell);
    }

    fn places_changed(&mut self) {
        self.places.load();
    }

    /// Reads every folder again.
    fn reload(&mut self) {
        for pane in self.tabs.iter_mut().flat_map(|t| &mut t.panes) {
            if system::is_folder(pane.dir()) {
                pane.reload();
            } else {
                pane.navigate(system::home());
            }
        }
        self.listings.forget();
        self.places.load();
    }

    // ----- opening -------------------------------------------------------------------------

    /// A folder is gone into; a file is opened with its application, or chosen.
    fn open_path(&mut self, shell: &mut Shell, path: PathBuf) {
        let Some(pane) = self.pane() else { return };
        if pane.is_in_trash() {
            return;
        }
        if system::is_folder(&path) {
            if let Some(pane) = self.pane_mut() {
                pane.navigate(path);
            }
            return;
        }
        if let Some(chooser) = &mut self.chooser {
            let Some(entry) = Entry::at(path) else { return };
            let pane = self.tabs[self.current].pane();
            let outcome = chooser.opened(&entry, pane);
            self.chooser_outcome(shell, outcome);
        } else {
            self.gio.open(path);
        }
    }

    fn open_in_tab(&mut self, ctx: &Context, path: PathBuf) {
        if self.chooser.is_none() && system::is_folder(&path) {
            self.add_tab(ctx, path);
        }
    }

    fn preview(&mut self, ctx: &Context) {
        let Some(pane) = self.pane() else { return };
        if pane.is_in_trash() {
            return;
        }
        let paths = pane.selected_paths();
        if paths.is_empty() {
            return;
        }
        if system::spawn(
            std::process::Command::new("nodalix-vista")
                .arg("--")
                .args(paths),
        )
        .is_err()
        {
            self.say(ctx, tr("Can't open the preview"));
        }
    }

    // ----- actions -------------------------------------------------------------------------

    fn can(&self) -> Can {
        Can {
            undo: self.jobs.can_undo(),
            redo: self.jobs.can_redo(),
            choosing: self.chooser.is_some(),
        }
    }

    fn act(&mut self, shell: &mut Shell, act: Act) {
        let ctx = shell.ctx.clone();
        let can = self.can();
        let Some(pane) = self.pane() else { return };
        if !actions::enabled(act, pane, can) {
            return;
        }
        let dir = pane.dir().to_path_buf();
        let selected = pane.selected();
        let paths = pane.selected_paths();
        let folder = pane.selected_folder();
        let settings = self.settings;
        match act {
            Act::Back => self.pane_mut().into_iter().for_each(Pane::go_back),
            Act::Forward => self.pane_mut().into_iter().for_each(Pane::go_forward),
            Act::Up => {
                if let Some(pane) = self.pane_mut() {
                    if let Some(parent) = pane.parent() {
                        pane.navigate(parent);
                        pane.select_after_load(vec![dir]);
                    }
                }
            }
            Act::Home => {
                if let Some(pane) = self.pane_mut() {
                    pane.navigate(system::home());
                }
            }
            Act::Refresh => self.reload(),
            Act::Open => match selected.as_slice() {
                [one] => self.open_path(shell, one.path.clone()),
                many => {
                    for entry in many.iter().filter(|e| !e.is_dir) {
                        self.open_path(shell, entry.path.clone());
                    }
                }
            },
            Act::OpenInTab => {
                if let Some(folder) = folder {
                    self.open_in_tab(&ctx, folder);
                }
            }
            Act::OpenWith => {
                if let Some(one) = selected.first() {
                    self.gio.apps_for(one.path.clone(), one.is_dir);
                    self.open_sheet(Sheet::open_with(one.path.clone()));
                }
            }
            Act::Preview => self.preview(&ctx),
            Act::Properties => {
                if !selected.is_empty() {
                    self.open_sheet(Sheet::properties(&ctx, selected));
                }
            }
            Act::NewFolder => {
                let name = name_of(&names::unique_path(&dir, tr("Untitled folder")));
                self.open_sheet(Sheet::name(Naming::Folder(dir), name));
            }
            Act::NewFile => {
                let proposal = format!("{}.txt", tr("Untitled document"));
                let name = name_of(&names::unique_path(&dir, &proposal));
                self.open_sheet(Sheet::name(Naming::File(dir), name));
            }
            Act::Rename => {
                if let Some(one) = selected.first() {
                    let naming = Naming::Rename(one.path.clone());
                    self.open_sheet(Sheet::name(naming, one.name.clone()));
                }
            }
            Act::Duplicate => self.jobs.duplicate(&ctx, dir, paths),
            Act::Copy => self.platform.copy(Mode::Copy, paths),
            Act::Cut => self.platform.copy(Mode::Cut, paths),
            Act::CopyPath => {
                let what = if paths.is_empty() { vec![dir] } else { paths };
                ctx.copy_text(archivador_core::clipboard::locations_text(&what));
                self.say(&ctx, tr("Location copied"));
            }
            Act::Paste => {
                self.paste_into = Some(dir);
                self.platform.paste(&ctx);
            }
            Act::SelectAll => {
                if let Some(pane) = self.pane_mut() {
                    let listed: Vec<PathBuf> =
                        pane.rows().iter().map(|r| r.entry.path.clone()).collect();
                    let listed: Vec<&Path> = listed.iter().map(PathBuf::as_path).collect();
                    pane.selection.all(&listed);
                }
            }
            Act::Trash => self.jobs.move_to_trash(&ctx, paths),
            Act::Delete => {
                let heading = match selected.as_slice() {
                    [one] => format!("{} {}?", tr("Delete"), one.name),
                    many => format!("{} {}?", tr("Delete"), items(many.len())),
                };
                self.pending = paths;
                self.dialogs.present(Dialog::Confirm {
                    heading,
                    body: tr("It will be deleted for good. This can't be undone.").to_owned(),
                    accept: tr("Delete").to_owned(),
                    ask: Asked::DeleteForever,
                });
            }
            Act::Restore => {
                let stored = selected
                    .into_iter()
                    .map(|e| (name_of(&e.path), e.name))
                    .collect();
                self.jobs.restore(&ctx, stored);
            }
            Act::EmptyTrash => self.dialogs.present(Dialog::Confirm {
                heading: tr("Empty the trash").to_owned(),
                body: tr("Everything in the trash will be deleted for good.").to_owned(),
                accept: tr("Empty the trash").to_owned(),
                ask: Asked::EmptyTrash,
            }),
            Act::Undo => self.jobs.undo(&ctx, false),
            Act::Redo => self.jobs.undo(&ctx, true),
            Act::Favorite => {
                if let Some(folder) = folder {
                    let list = system::load_bookmarks();
                    let (list, said) = if self.places.is_pinned(&folder) {
                        (bookmarks::remove(list, &folder), "Removed from Favorites")
                    } else {
                        (bookmarks::add(list, &folder), "Added to Favorites")
                    };
                    system::save_bookmarks(&list);
                    self.places_changed();
                    self.say(&ctx, tr(said));
                }
            }
            Act::Customize => {
                if let Some(folder) = folder {
                    self.open_sheet(Sheet::customize(folder));
                }
            }
            Act::Terminal => {
                let dir = folder.unwrap_or(dir);
                let mut command = std::process::Command::new("nodalix-terminal");
                command.arg("--working-directory").arg(&dir);
                if system::spawn(&mut command).is_err() {
                    self.say(&ctx, tr("Can't open the terminal"));
                }
            }
            Act::Extract => self.jobs.extract(&ctx, dir, paths),
            Act::Compress => {
                let name = crate::ops::archive_name(&dir, &selected);
                self.open_sheet(Sheet::name(Naming::Compress(dir, paths), name));
            }
            Act::Send => {
                self.gio.nearby();
                self.open_sheet(Sheet::send(paths));
            }
            Act::ConnectServer => self.open_sheet(Sheet::server()),
            Act::Search => {
                if let Some(pane) = self.pane_mut() {
                    if pane.search_open {
                        pane.close_search();
                    } else {
                        pane.search_open = true;
                        ctx.data_mut(|d| d.insert_temp(Id::unique("focus-search"), true));
                    }
                }
            }
            Act::Location => {
                if let Some(pane) = self.pane_mut() {
                    pane.location = Some(if pane.is_virtual() {
                        String::new()
                    } else {
                        pane.dir().to_string_lossy().into_owned()
                    });
                    ctx.data_mut(|d| d.insert_temp(Id::unique("focus-location"), true));
                }
            }
            Act::ShowHidden => {
                let mut settings = settings;
                settings.show_hidden = !settings.show_hidden;
                self.change_settings(shell, settings);
            }
            Act::Descending => {
                let mut settings = settings;
                settings.descending = !settings.descending;
                self.change_settings(shell, settings);
            }
            Act::Sort(key) => {
                let mut settings = settings;
                // A click on the key in use turns the order round.
                settings.descending = settings.sort == key && !settings.descending;
                settings.sort = key;
                self.change_settings(shell, settings);
            }
            Act::Show(view) => {
                let mut settings = settings;
                settings.view = view;
                self.change_settings(shell, settings);
            }
            Act::NewTab => self.add_tab(&ctx, dir),
            Act::NextTab => self.current = tabs::cycle(self.tabs.len(), self.current, true),
            Act::PreviousTab => self.current = tabs::cycle(self.tabs.len(), self.current, false),
            Act::Split => self.toggle_split(&ctx),
            Act::Close => {
                if self.chooser.is_some() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                } else {
                    self.close_tab(&ctx, self.current);
                }
            }
            Act::Preferences => self.open_sheet(Sheet::Preferences),
            Act::Shortcuts => self.dialogs.present(Dialog::Shortcuts(SECTIONS)),
            Act::About => self.dialogs.present(Dialog::About {
                name: tr("Files").to_owned(),
                comments: tr("Archivador, the Nodalix file manager.").to_owned(),
                version: env!("CARGO_PKG_VERSION"),
                icon: "folder",
            }),
        }
    }

    // ----- choosing ------------------------------------------------------------------------

    fn chooser_outcome(&mut self, shell: &mut Shell, outcome: Outcome) {
        match outcome {
            Outcome::Nothing => {}
            Outcome::Go(folder) => {
                if let Some(pane) = self.pane_mut() {
                    pane.navigate(folder);
                }
            }
            Outcome::Replace(target) => {
                // The Enter that asked to save must not answer the question too.
                shell
                    .ctx
                    .input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
                let heading = fmt("Replace {}?", &name_of(&target));
                self.pending = vec![target];
                self.dialogs.present(Dialog::Confirm {
                    heading,
                    body: tr("A file with this name is already there. Its contents will be lost.")
                        .to_owned(),
                    accept: tr("Replace").to_owned(),
                    ask: Asked::Replace,
                });
            }
            Outcome::Chosen(paths) => {
                let (Some(chooser), Some(pane)) = (&self.chooser, self.pane()) else {
                    return;
                };
                let answer = chooser.answer(&paths, pane);
                self.answer_chooser(shell, &answer);
            }
            Outcome::Cancel => self.answer_chooser(shell, &choose::Answer::Cancelled),
        }
    }

    /// Writes the answer for the portal service and closes.
    fn answer_chooser(&mut self, shell: &mut Shell, answer: &choose::Answer) {
        if self.chooser.take().is_none() {
            return;
        }
        match serde_json::to_string(answer) {
            Ok(text) => {
                let mut out = std::io::stdout();
                let _ = writeln!(out, "{text}");
                let _ = out.flush();
            }
            Err(error) => eprintln!("archivador: {error}"),
        }
        shell.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    // ----- what happens off the window -----------------------------------------------------

    fn receive(&mut self, shell: &mut Shell) {
        let ctx = shell.ctx.clone();
        while let Ok(event) = self.gio.events.try_recv() {
            match event {
                giothread::Event::Devices(devices) => {
                    self.devices = devices;
                    self.places.load();
                    // A drive that was taken out leaves its folders.
                    for pane in self.tabs.iter_mut().flat_map(|t| &mut t.panes) {
                        if !system::is_folder(pane.dir()) {
                            pane.navigate(system::home());
                        }
                    }
                }
                giothread::Event::Open(path) => {
                    if let Some(pane) = self.pane_mut() {
                        pane.navigate(path);
                    }
                }
                giothread::Event::Server { uri, path } => match path {
                    Some(path) => {
                        system::save_servers(&servers::remember(&system::load_servers(), &uri));
                        self.places_changed();
                        if let Some(pane) = self.pane_mut() {
                            pane.navigate(path);
                        }
                    }
                    None => {
                        let text = fmt("Can't browse {}", &servers::label(&uri));
                        self.say(&ctx, text);
                    }
                },
                giothread::Event::Ask(id, ask) => self.open_sheet(Sheet::mount(id, ask)),
                giothread::Event::Apps { path, apps } => {
                    if let Some(Sheet::OpenWith(open)) = &mut self.sheet {
                        if open.path == path {
                            open.apps = Some(apps);
                        }
                    }
                }
                giothread::Event::Nearby(devices) => {
                    if let Some(Sheet::Send(send)) = &mut self.sheet {
                        send.devices = Some(devices);
                    }
                }
                giothread::Event::Toast(text) => self.say(&ctx, text),
                giothread::Event::Done => {
                    self.busy = self.busy.saturating_sub(1);
                    self.places_changed();
                }
            }
        }
        for outcome in self.jobs.finished() {
            if let Some((dir, files)) = outcome.show {
                for pane in self.tabs.iter_mut().flat_map(|t| &mut t.panes) {
                    if pane.dir() == dir {
                        pane.select_after_load(files.clone());
                    }
                }
            }
            if let Some(text) = outcome.toast {
                self.say(&ctx, text);
            }
            if !outcome.refused.is_empty() {
                let (paths, errors): (Vec<PathBuf>, Vec<String>) =
                    outcome.refused.into_iter().unzip();
                let heading = tr("It can't be moved to the trash").to_owned();
                let body = format!(
                    "{}\n{}",
                    errors.first().map(String::as_str).unwrap_or_default(),
                    tr("It will be deleted for good. This can't be undone.")
                );
                self.pending = paths;
                self.dialogs.present(Dialog::Confirm {
                    heading,
                    body,
                    accept: tr("Delete").to_owned(),
                    ask: Asked::DeleteForever,
                });
            }
            self.reload();
        }
        if let Some(clipboard) = self
            .paste_into
            .is_some()
            .then(|| self.platform.pasted())
            .flatten()
        {
            if let Some(dir) = self.paste_into.take() {
                self.jobs.transfer(&ctx, clipboard, dir);
            }
        }
    }

    /// Files dropped on `into`, from this window or from another program.
    fn drop_files(&mut self, ctx: &Context, files: Vec<PathBuf>, into: &Path, copy: bool) {
        if system::is_trash(into) {
            self.jobs.move_to_trash(ctx, files);
            return;
        }
        if system::is_recent(into) {
            return;
        }
        let files: Vec<PathBuf> = files
            .into_iter()
            .filter(|f| f != into && !into.starts_with(f))
            .filter(|f| copy || f.parent() != Some(into))
            .collect();
        if files.is_empty() || !(system::is_remote(into) || into.is_dir()) {
            return;
        }
        let mode = if copy { Mode::Copy } else { Mode::Cut };
        self.jobs
            .transfer(ctx, Clipboard::new(mode, files), into.to_path_buf());
    }

    /// The drag of this window: where it is, what it is over, and the files leaving for another
    /// program.
    fn dragging(&mut self, ui: &Ui, look: &Look, targets: &[Target]) {
        let ctx = ui.ctx().clone();
        let (pointer, released, ctrl, time, inside) = ctx.input(|i| {
            let pointer = i.pointer.latest_pos();
            (
                pointer,
                i.pointer.any_released(),
                i.modifiers.command,
                i.time,
                pointer.is_some_and(|p| i.content_rect().contains(p)),
            )
        });
        // Files another program carries over the window.
        let carried = ctx.input(|i| !i.raw.hovered_files.is_empty());
        let over = pointer
            .and_then(|p| targets.iter().rev().find(|t| t.rect.contains(p)))
            .cloned();
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if !dropped.is_empty() {
            let files = platform::dropped(&dropped);
            // Our own drag comes back as a drop: it moves, unless Ctrl says otherwise.
            let ours = self
                .drag
                .take()
                .is_some_and(|d| files.iter().all(|f| d.paths.contains(f)));
            let into = over.map(|t| t.into).or_else(|| {
                self.pane()
                    .filter(|p| !p.is_virtual())
                    .map(|p| p.dir().to_path_buf())
            });
            if let Some(into) = into {
                self.drop_files(&ctx, files, &into, platform::drop_copies(ours, ctrl));
            }
            self.spring = None;
            return;
        }
        if self.drag.is_none() && !carried {
            self.spring = None;
            return;
        }
        // Held over a folder, it opens.
        match &over {
            Some(target) if target.into.is_dir() && !system::is_virtual(&target.into) => {
                let current = self.pane().is_some_and(|p| p.dir() == target.into);
                match &self.spring {
                    Some((folder, since)) if *folder == target.into => {
                        if time - since >= SPRING && !current {
                            let into = target.into.clone();
                            self.spring = None;
                            if let Some(pane) = self.pane_mut() {
                                pane.navigate(into);
                            }
                        } else {
                            ctx.request_repaint_after(Duration::from_millis(100));
                        }
                    }
                    _ => {
                        self.spring = Some((target.into.clone(), time));
                        ctx.request_repaint_after(Duration::from_millis(100));
                    }
                }
            }
            _ => self.spring = None,
        }
        if let Some(target) = &over {
            let accent = look.color(look.palette.accent_default);
            ui.painter().rect_stroke(
                target.rect.shrink(1.0),
                CornerRadius::same(8),
                egui::Stroke::new(2.0, accent),
                egui::StrokeKind::Inside,
            );
        }
        let Some(drag) = &self.drag else { return };
        if released {
            let paths = drag.paths.clone();
            self.drag = None;
            self.spring = None;
            if let Some(target) = over {
                // Dropping on the folder they are in does nothing.
                self.drop_files(&ctx, paths, &target.into, ctrl);
            }
            return;
        }
        if !inside && pointer.is_some() {
            // Out of the window: the files are for another program now.
            let icon = None;
            if self.platform.drag(drag.paths.clone(), icon) {
                ctx.input_mut(|i| i.pointer = Default::default());
                return;
            }
        }
        if let Some(pointer) = pointer {
            let text = match drag.paths.as_slice() {
                [one] => name_of(one),
                many => items(many.len()),
            };
            egui::Area::new(Id::unique("carried"))
                .order(egui::Order::Tooltip)
                .fixed_pos(pointer + vec2(14.0, 10.0))
                .interactable(false)
                .show(&ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.label(egui::RichText::new(text).font(look.medium(12.5)));
                    });
                });
        }
        ctx.request_repaint();
    }

    // ----- keys ----------------------------------------------------------------------------

    fn keys(&mut self, shell: &mut Shell) {
        let ctx = shell.ctx.clone();
        // An open menu has the keys: Escape closes it, and nothing reaches the files.
        if self.sheet.is_some()
            || self.dialogs.is_open()
            || self.menu.is_some()
            || egui::Popup::is_any_open(&ctx)
        {
            return;
        }
        // A text box keeps its own keys: nothing happens to the files while typing.
        if ctx.text_edit_focused() {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                if let Some(pane) = self.pane_mut() {
                    if pane.location.take().is_none() {
                        pane.close_search();
                    }
                }
                ctx.memory_mut(|m| {
                    if let Some(id) = m.focused() {
                        m.surrender_focus(id);
                    }
                });
            }
            return;
        }
        let mut clipboard = None;
        ctx.input(|i| {
            for event in &i.events {
                match event {
                    egui::Event::Copy => clipboard = Some(Act::Copy),
                    egui::Event::Cut => clipboard = Some(Act::Cut),
                    egui::Event::Paste(_) => clipboard = Some(Act::Paste),
                    _ => {}
                }
            }
        });
        if let Some(act) = clipboard {
            self.act(shell, act);
        }
        if let Some(act) = accel::first(&ctx, actions::ACCELS) {
            self.act(shell, act);
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Space)) {
            self.act(shell, Act::Preview);
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            if self.chooser.is_some() {
                self.chooser_outcome(shell, Outcome::Cancel);
            } else if let Some(pane) = self.pane_mut() {
                if pane.search_open {
                    pane.close_search();
                } else {
                    pane.selection.clear();
                }
            }
        }
    }

    // ----- drawing -------------------------------------------------------------------------

    /// The path as buttons, one a folder, or the field to type it in.
    fn path_bar(&mut self, ui: &mut Ui, shell: &mut Shell, width: f32) {
        let ctx = shell.ctx.clone();
        let look = &shell.look;
        let Some(tab) = self.tabs.get_mut(self.current) else {
            return;
        };
        let pane = tab.pane_mut();
        if let Some(text) = &mut pane.location {
            let id = Id::unique("location");
            let response = ui.add(
                egui::TextEdit::singleline(text)
                    .id(id)
                    .desired_width(width)
                    .hint_text(tr("Type a location")),
            );
            if ctx.data_mut(|d| d.remove_temp::<bool>(Id::unique("focus-location"))) == Some(true) {
                response.request_focus();
            } else if response.lost_focus() {
                if ui.input(|i| i.key_pressed(Key::Enter)) {
                    let typed = pane.location.take().unwrap_or_default();
                    self.go_to_typed(shell, &typed);
                } else {
                    pane.location = None;
                }
            }
            return;
        }
        let dir = pane.dir().to_path_buf();
        let home = system::home();
        if pane.is_virtual() {
            let text = system::title_of(&dir);
            ui.label(
                egui::RichText::new(text)
                    .font(look.strong(14.0))
                    .color(look.ink()),
            );
            return;
        }
        let crumbs = places::breadcrumbs(&dir, &home);
        let labels: Vec<String> = crumbs
            .iter()
            .map(|c| c.label.clone().unwrap_or_else(|| tr("Home").to_owned()))
            .collect();
        // As many as fit, from the end; the ones before are behind "…".
        let widths: Vec<f32> = labels
            .iter()
            .map(|l| {
                ui.painter()
                    .layout_no_wrap(l.clone(), look.medium(13.0), look.ink())
                    .size()
                    .x
                    + 34.0
            })
            .collect();
        let mut first = widths.len().saturating_sub(1);
        let mut used = widths.last().copied().unwrap_or(0.0);
        while first > 0 && used + widths[first - 1] + 30.0 <= width {
            first -= 1;
            used += widths[first];
        }
        let mut go = None;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            ui.set_max_width(width);
            if first > 0 && ui.add(egui::Button::new("…").frame(false)).clicked() {
                go = Some(crumbs[first - 1].path.clone());
            }
            for (at, crumb) in crumbs.iter().enumerate().skip(first) {
                if at > first {
                    let (rect, _) = ui.allocate_exact_size(vec2(10.0, 20.0), egui::Sense::hover());
                    widgets::icon(
                        ui,
                        Rect::from_center_size(rect.center(), vec2(10.0, 10.0)),
                        "chevron-right",
                        look.faint(),
                    );
                }
                let last = at + 1 == crumbs.len();
                let font = if last {
                    look.strong(13.0)
                } else {
                    look.regular(13.0)
                };
                let ink = if last { look.ink() } else { look.quiet() };
                let text = egui::RichText::new(&labels[at]).font(font).color(ink);
                let response = ui.add(
                    egui::Button::new(text)
                        .frame_when_inactive(false)
                        .truncate(),
                );
                if response.clicked() {
                    if last {
                        pane.location = Some(dir.to_string_lossy().into_owned());
                        ctx.data_mut(|d| d.insert_temp(Id::unique("focus-location"), true));
                    } else {
                        go = Some(crumb.path.clone());
                    }
                }
                if response.middle_clicked() {
                    ctx.data_mut(|d| d.insert_temp(Id::unique("crumb-tab"), crumb.path.clone()));
                }
            }
        });
        if let Some(path) = go {
            pane.navigate(path);
        }
        if let Some(path) = ctx.data_mut(|d| d.remove_temp::<PathBuf>(Id::unique("crumb-tab"))) {
            self.open_in_tab(&ctx, path);
        }
    }

    /// Goes where the person typed: `~` is home, and a file is opened.
    fn go_to_typed(&mut self, shell: &mut Shell, typed: &str) {
        let typed = typed.trim();
        if typed.is_empty() {
            return;
        }
        let path = match typed.strip_prefix('~') {
            Some(rest) => system::home().join(rest.trim_start_matches('/')),
            None => PathBuf::from(typed),
        };
        let path = match self.pane() {
            Some(pane) if path.is_relative() && !pane.is_virtual() => pane.dir().join(path),
            _ => path,
        };
        if system::is_folder(&path) {
            if let Some(pane) = self.pane_mut() {
                pane.navigate(path);
            }
        } else if path.exists() {
            self.open_path(shell, path);
        } else {
            let text = fmt("Can't open {}", typed);
            self.say(&shell.ctx.clone(), text);
        }
    }

    fn header(&mut self, ui: &mut Ui, shell: &mut Shell, row: Rect) {
        let (mut left, mut chosen): (Option<Act>, Option<Act>) = (None, None);
        let can = self.can();
        let Some(pane) = self.pane() else { return };
        let enabled = [Act::Back, Act::Forward, Act::Up].map(|a| actions::enabled(a, pane, can));
        let searching = pane.search_open;
        let busy = pane.is_busy() || self.busy > 0;
        let settings = self.settings;
        let choosing = self.chooser.is_some();
        // What the buttons of both ends take, so that the path does not run under them.
        let room = (row.width() - 360.0).max(120.0);
        let look_ptr = &shell.look;
        let look = Look {
            mode: look_ptr.mode,
            palette: look_ptr.palette,
            system: look_ptr.system,
        };
        let inner = row.shrink2(vec2(10.0, 8.0));
        window::header(
            ui,
            &look,
            row,
            "",
            "",
            |ui| {
                for (at, (icon, label, act)) in [
                    ("arrow-left", "Back", Act::Back),
                    ("arrow-right", "Forward", Act::Forward),
                    ("arrow-up", "Parent folder", Act::Up),
                ]
                .into_iter()
                .enumerate()
                {
                    ui.add_enabled_ui(enabled[at], |ui| {
                        if widgets::icon_button(ui, &look, icon, tr(label)).clicked() {
                            left = Some(act);
                        }
                    });
                }
                ui.add_space(8.0);
                self.path_bar(ui, shell, room.min(inner.width() - 330.0).max(80.0));
            },
            |ui| {
                if !choosing {
                    let menu: Vec<Vec<widgets::MenuLine<'_, Act>>> = actions::main_menu()
                        .into_iter()
                        .map(|section| section.into_iter().map(menu_line).collect())
                        .collect();
                    if let Some(act) =
                        widgets::menu_button(ui, &look, "more-horizontal", tr("Main menu"), &menu)
                    {
                        chosen = Some(act);
                    }
                }
                if let Some(act) = view_menu(ui, &look, settings) {
                    chosen = Some(act);
                }
                if widgets::icon_button(ui, &look, "search", tr("Search")).clicked() {
                    chosen = Some(Act::Search);
                }
                if searching {
                    let at = ui.min_rect().left();
                    let mark = Rect::from_center_size(
                        pos2(at + 17.0, row.center().y + 15.0),
                        vec2(14.0, 3.0),
                    );
                    ui.painter()
                        .rect_filled(mark, 1.5, look.color(look.palette.accent_default));
                }
                if busy {
                    ui.add(egui::Spinner::new().size(16.0));
                }
            },
        );
        if let Some(act) = left.or(chosen) {
            self.act(shell, act);
        }
    }

    fn strip(&mut self, ui: &mut Ui, shell: &mut Shell, area: Rect) {
        let names: Vec<String> = self.tabs.iter().map(|t| t.pane().title()).collect();
        let add = Rect::from_min_size(pos2(area.right() - 34.0, area.top()), vec2(34.0, 34.0));
        let pressed = widgets::tabs(
            ui,
            &shell.look,
            Rect::from_min_max(area.min, pos2(add.left() - 6.0, area.bottom())),
            &names,
            self.current,
            tr("Close tab"),
        );
        let mut child = ui.new_child(UiBuilder::new().id_salt("new tab").max_rect(add));
        if widgets::icon_button(&mut child, &shell.look, "plus", tr("New tab")).clicked() {
            self.act(shell, Act::NewTab);
        }
        if let Some(at) = pressed.show {
            self.current = at;
        }
        if let Some(at) = pressed.close {
            self.close_tab(&shell.ctx.clone(), at);
        }
    }

    /// The bar of each operation that is taking long, at the foot of the files.
    fn job_bars(&mut self, ui: &mut Ui, look: &Look, content: Rect) {
        let waiting: Vec<_> = self
            .jobs
            .running
            .iter()
            .filter(|job| job.started.elapsed() >= crate::ops::WORTH_SHOWING)
            .collect();
        if waiting.is_empty() {
            return;
        }
        let ctx = ui.ctx().clone();
        egui::Area::new(Id::unique("jobs"))
            .order(egui::Order::Middle)
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(pos2(content.center().x, content.bottom() - STATUS - 6.0))
            .show(&ctx, |ui| {
                for job in waiting {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.set_width(360.0);
                        ui.label(egui::RichText::new(&job.title).font(look.medium(13.0)));
                        ui.horizontal(|ui| {
                            // Some operations cannot say how far they are.
                            let done = job.progress.fraction();
                            ui.add(
                                egui::ProgressBar::new(done.unwrap_or(0.0) as f32)
                                    .animate(done.is_none())
                                    .desired_width(310.0)
                                    .desired_height(8.0),
                            );
                            if widgets::icon_button(ui, look, "close", tr("Cancel")).clicked() {
                                job.progress.cancel();
                            }
                        });
                    });
                }
            });
        ctx.request_repaint_after(Duration::from_millis(100));
    }

    /// One pane: its search bar, its files and the line under them.
    fn pane_island(
        &mut self,
        ui: &mut Ui,
        shell: &mut Shell,
        at: usize,
        area: Rect,
        cx_events: &mut Vec<(usize, Ev)>,
        targets: &mut Vec<Target>,
    ) {
        let look = &shell.look;
        window::island(ui, look, area);
        let Some(tab) = self.tabs.get_mut(self.current) else {
            return;
        };
        let split = tab.panes.len() > 1;
        let active = tab.active == at;
        let multiple = self.chooser.as_ref().is_none_or(Chooser::multiple);
        let dragging: &[PathBuf] = self.drag.as_ref().map_or(&[], |d| &d.paths);
        let Some(thumbs) = self.thumbs.as_mut() else {
            return;
        };
        // A click anywhere in a pane makes it the one the keys and menus act on.
        if split
            && !active
            && ui.input(|i| {
                i.pointer.any_pressed()
                    && i.pointer.interact_pos().is_some_and(|p| area.contains(p))
            })
        {
            tab.active = at;
        }
        let pane = &mut tab.panes[at];
        let mut inner = area.shrink(4.0);
        if split {
            let caption = Rect::from_min_size(inner.min, vec2(inner.width(), 22.0));
            let title = system::title_of(pane.dir());
            let ink = if tab.active == at {
                look.ink()
            } else {
                look.faint()
            };
            views::line(
                ui,
                caption.center(),
                Align2::CENTER_CENTER,
                &title,
                look.medium(12.5),
                ink,
                caption.width() - 16.0,
            );
            inner.min.y += 24.0;
        }
        if pane.search_open {
            let bar = Rect::from_min_size(inner.min, vec2(inner.width(), 40.0));
            let mut child = ui.new_child(
                UiBuilder::new()
                    .id_salt(("search", pane.id))
                    .max_rect(bar.shrink2(vec2(8.0, 4.0)))
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            let id = Id::unique(("search text", pane.id));
            let width = (bar.width() - 230.0).max(80.0);
            let field = child.add(
                egui::TextEdit::singleline(&mut pane.search)
                    .id(id)
                    .hint_text(tr("Search"))
                    .desired_width(width),
            );
            if ui
                .ctx()
                .data_mut(|d| d.remove_temp::<bool>(Id::unique("focus-search")))
                == Some(true)
            {
                field.request_focus();
            }
            child.add_space(8.0);
            widgets::switch(
                &mut child,
                look,
                &mut pane.search_below,
                tr("In subfolders"),
            );
            child.label(egui::RichText::new(tr("In subfolders")).color(look.quiet()));
            inner.min.y += 40.0;
        }
        let status = (!pane.rows().is_empty()).then(|| pane.status());
        if let Some(status) = &status {
            let line = Rect::from_min_max(pos2(inner.left(), inner.bottom() - STATUS), inner.max);
            views::line(
                ui,
                line.center(),
                Align2::CENTER_CENTER,
                status,
                look.regular(12.0),
                look.quiet(),
                line.width() - 16.0,
            );
            inner.max.y -= STATUS;
        }
        let keyboard = tab.active == at
            && self.sheet.is_none()
            && !self.dialogs.is_open()
            && self.menu.is_none()
            && !egui::Popup::is_any_open(ui.ctx())
            && !ui.ctx().text_edit_focused();
        let mut cx = views::Ctx {
            look,
            icons: &mut self.icons,
            thumbs,
            multiple,
            keyboard,
            dragging,
            events: Vec::new(),
            targets: Vec::new(),
        };
        // Only the pane in use takes the keyboard.
        if tab.active == at {
            views::show(ui, &mut cx, &mut self.listings, pane, inner);
        } else {
            ui.scope(|ui| {
                ui.multiply_opacity(0.75);
                views::show(ui, &mut cx, &mut self.listings, pane, inner);
            });
        }
        cx_events.extend(cx.events.into_iter().map(|e| (at, e)));
        targets.extend(cx.targets);
    }

    fn view_events(&mut self, shell: &mut Shell, events: Vec<(usize, Ev)>) {
        for (at, event) in events {
            if let Some(tab) = self.tabs.get_mut(self.current) {
                if at < tab.panes.len() {
                    tab.active = at;
                }
            }
            match event {
                Ev::Open(path) => self.open_path(shell, path),
                Ev::OpenInTab(path) => self.open_in_tab(&shell.ctx.clone(), path),
                Ev::Go(path) => {
                    if let Some(pane) = self.pane_mut() {
                        pane.navigate(path);
                    }
                }
                Ev::Menu(pos, on_files) => {
                    let can = self.can();
                    let Some(pane) = self.pane() else { continue };
                    let pinned = pane
                        .selected_folder()
                        .is_some_and(|f| self.places.is_pinned(&f));
                    let sections = actions::context_menu(pane, on_files, pinned, can);
                    if !sections.is_empty() {
                        self.turn += 1;
                        self.menu = Some(Menu {
                            opened: shell.ctx.cumulative_frame_nr(),
                            at: pos,
                            sections,
                            turn: self.turn,
                        });
                    }
                }
                Ev::Drag => {
                    if let Some(pane) = self.pane() {
                        let paths = pane.selected_paths();
                        if !paths.is_empty() {
                            self.drag = Some(Drag { paths });
                        }
                    }
                }
                Ev::Sort(key) => self.act(shell, Act::Sort(key)),
                Ev::Act(act) => self.act(shell, act),
            }
        }
    }

    fn context_menu(&mut self, ui: &mut Ui, shell: &mut Shell) {
        let Some(menu) = &self.menu else { return };
        let look = &shell.look;
        let ctx = ui.ctx().clone();
        let id = Id::unique(("context", menu.turn));
        let mut chosen = None;
        let mut close = false;
        let area = egui::Area::new(id)
            .order(egui::Order::Foreground)
            .fixed_pos(menu.at)
            .constrain(true)
            .show(&ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width(look.size(240.0));
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (at, section) in menu.sections.iter().enumerate() {
                        if at > 0 {
                            ui.separator();
                        }
                        for line in section {
                            let keys = actions::shortcut(line.act);
                            let note = if keys.is_empty() {
                                String::new()
                            } else {
                                accel::label(keys, nodalix_base::spanish())
                            };
                            let response = ui.scope(|ui| {
                                if line.danger {
                                    ui.visuals_mut().override_text_color =
                                        Some(look.color(look.palette.status_danger_fg));
                                }
                                widgets::row(ui, look, line.icon, line.label, &note, false)
                            });
                            if response.inner.clicked() {
                                chosen = Some(line.act);
                            }
                        }
                    }
                });
            });
        let rect = area.response.rect;
        // Not in the frame that opened it: a quick click can press and release within one.
        let fresh = ctx.cumulative_frame_nr() <= menu.opened;
        ctx.input(|i| {
            let outside = i.pointer.interact_pos().is_some_and(|p| !rect.contains(p));
            if !fresh && i.pointer.any_pressed() && outside {
                close = true;
            }
        });
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            close = true;
        }
        if chosen.is_some() || close {
            self.menu = None;
            ctx.request_repaint();
        }
        if let Some(act) = chosen {
            self.act(shell, act);
        }
    }

    fn cards(&mut self, shell: &mut Shell) {
        let ctx = shell.ctx.clone();
        let mut done = Vec::new();
        if let Some(mut sheet) = self.sheet.take() {
            let look = &shell.look;
            let home = system::home();
            let mounted =
                |a: &archivador_core::cloud::Account| system::is_mounted(&a.mount_point(&home));
            let mut cx = sheets::Cx {
                look,
                icons: &mut self.icons,
                settings: self.settings,
                clouds: &self.places.clouds,
                mounted: &mounted,
            };
            if !sheets::show(&ctx, &mut sheet, self.turn, &mut cx, &mut done) {
                self.sheet = Some(sheet);
            }
        }
        for done in done {
            self.card_done(shell, done);
        }
        if let Some(Said::Yes(asked)) = self.dialogs.show(&ctx, &shell.look, tr) {
            let paths = std::mem::take(&mut self.pending);
            match asked {
                Asked::DeleteForever => {
                    let in_trash = self.pane().is_some_and(Pane::is_in_trash);
                    self.jobs.delete(&ctx, paths, in_trash);
                }
                Asked::EmptyTrash => self.jobs.empty_trash(&ctx),
                Asked::Replace => self.chooser_outcome(shell, Outcome::Chosen(paths)),
            }
        }
    }

    fn card_done(&mut self, shell: &mut Shell, done: Done) {
        let ctx = shell.ctx.clone();
        match done {
            Done::Named(naming, name) => self.named(&ctx, naming, name),
            Done::Server(uri) => {
                self.busy += 1;
                self.gio.mount_server(uri);
            }
            Done::Answer(id, reply) => self.gio.answer(id, reply),
            Done::Copy(text) => {
                ctx.copy_text(text);
                self.say(&ctx, tr("Location copied"));
            }
            Done::Redraw => {
                self.icons.forget();
                self.reload();
            }
            Done::ChooseImage(folder) => {
                self.picture_for = Some(folder);
                shell
                    .desktop
                    .choose_files(tr("Choose image…"), tr("Images"), sheets::PICTURES);
            }
            Done::Launch(id, path) => self.gio.launch(id, path),
            Done::SendTo(device, paths) => {
                let unit = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis());
                let command =
                    archivador_core::localsend::send_command(&device, &paths, &unit.to_string());
                if let Some((program, arguments)) = command.split_first() {
                    match system::spawn(std::process::Command::new(program).args(arguments)) {
                        Ok(()) => {
                            let text = fmt("Sending to {}…", &device.label());
                            self.say(&ctx, text);
                        }
                        Err(error) => self.say(&ctx, error.to_string()),
                    }
                }
            }
            Done::Settings(settings) => self.change_settings(shell, settings),
            Done::CloudSettings => {
                let mut command = std::process::Command::new("nodalix-settings");
                command.env("NODALIX_SETTINGS_PAGE", "cloud");
                if system::spawn(&mut command).is_err() {
                    self.say(&ctx, tr("Can't open Settings"));
                }
            }
        }
    }

    /// Makes, renames or packs, under the name given.
    fn named(&mut self, ctx: &Context, naming: Naming, name: String) {
        use archivador_core::undo::Change;
        let made = match naming {
            Naming::Folder(dir) => ops::create_folder(&dir, &name).map(|p| (dir, p)),
            Naming::File(dir) => ops::create_file(&dir, &name).map(|p| (dir, p)),
            Naming::Rename(path) => {
                if name_of(&path) == name {
                    return;
                }
                match ops::rename(&path, &name) {
                    Ok(to) => {
                        self.jobs.record(Change::Moved(vec![(path, to.clone())]));
                        if let Some(pane) = self.pane_mut() {
                            pane.select_after_load(vec![to]);
                        }
                        self.reload();
                    }
                    Err(error) => self.say(ctx, format!("{name}: {error}")),
                }
                return;
            }
            Naming::Compress(dir, paths) => {
                self.jobs.compress(ctx, dir, paths, name);
                return;
            }
        };
        match made {
            Ok((dir, path)) => {
                self.jobs.record(Change::Made(vec![path.clone()]));
                if let Some(pane) = self.pane_mut().filter(|p| p.dir() == dir) {
                    pane.select_after_load(vec![path]);
                }
                self.reload();
            }
            Err(error) => self.say(ctx, format!("{name}: {error}")),
        }
    }

    /// Watches what is on screen, and reads again a moment after it changes.
    fn watch(&mut self, shell: &mut Shell) {
        let mut wanted: Vec<PathBuf> = self
            .tabs
            .iter()
            .flat_map(|t| &t.panes)
            .filter(|p| !p.is_virtual() && !system::is_remote(p.dir()))
            .map(|p| p.dir().to_path_buf())
            .collect();
        if self
            .tabs
            .iter()
            .any(|t| t.panes.iter().any(Pane::is_in_trash))
        {
            wanted.push(system::trash().files_dir().to_path_buf());
        }
        wanted.push(glib::user_config_dir().join("gtk-3.0"));
        wanted.push(glib::user_config_dir().join("nodalix"));
        wanted.sort();
        wanted.dedup();
        if wanted != self.watched {
            self.watched.clone_from(&wanted);
            shell.desktop.watch(wanted);
        }
        if let Some(at) = self.reload_at {
            let now = shell.ctx.input(|i| i.time);
            if now >= at {
                self.reload_at = None;
                self.reload();
            } else {
                shell
                    .ctx
                    .request_repaint_after(Duration::from_secs_f64(at - now));
            }
        }
    }

    /// Draws the whole window.
    fn draw(&mut self, ui: &mut Ui, shell: &mut Shell) {
        let (header, mut content) = window::frame(ui, &shell.look);
        self.header(ui, shell, header);

        if self.tabs.len() > 1 {
            let strip = Rect::from_min_size(content.min, vec2(content.width(), STRIP));
            self.strip(ui, shell, strip);
            content.min.y += STRIP;
        }

        let side = Rect::from_min_size(content.min, vec2(SIDEBAR, content.height()));
        window::island(ui, &shell.look, side);
        let title = self
            .chooser
            .as_ref()
            .map_or_else(|| tr("Files").to_owned(), Chooser::title);
        let (asked, mut targets) = {
            let current = self
                .pane()
                .map(|p| p.dir().to_path_buf())
                .unwrap_or_default();
            let mut child =
                ui.new_child(UiBuilder::new().id_salt("side").max_rect(side.shrink(6.0)));
            sidebar::show(
                &mut child,
                &shell.look,
                &sidebar::Shown {
                    title: &title,
                    places: &self.places,
                    devices: &self.devices,
                    current: &current,
                    show_root: self.settings.show_root,
                    choosing: self.chooser.is_some(),
                },
            )
        };
        let mut area = Rect::from_min_max(pos2(side.right() + GAP, content.top()), content.max);

        // The chooser's bar, under the files.
        if let Some(chooser) = &mut self.chooser {
            let saving = matches!(chooser.question.kind, choose::Kind::Save { .. });
            let height = if saving { 124.0 } else { 56.0 };
            let bar = Rect::from_min_max(pos2(area.left(), area.bottom() - height), area.max);
            window::island(ui, &shell.look, bar);
            area.max.y = bar.top() - GAP;
            let mut child = ui.new_child(
                UiBuilder::new()
                    .id_salt("chooser")
                    .max_rect(bar.shrink(10.0)),
            );
            if let Some(tab) = self.tabs.get_mut(self.current) {
                chooser.follow(tab.pane());
                let (outcome, refilter) = chooser.bar(&mut child, &shell.look, tab.pane());
                if refilter {
                    let shows = chooser.shows();
                    for pane in &mut tab.panes {
                        pane.shows = Some(shows.clone());
                        pane.refresh_rows();
                    }
                }
                self.chooser_outcome(shell, outcome);
            }
        }

        let mut events = Vec::new();
        let count = self.tabs.get(self.current).map_or(0, |t| t.panes.len());
        for at in 0..count {
            let width = (area.width() - GAP * (count as f32 - 1.0)) / count as f32;
            let pane_area = Rect::from_min_size(
                pos2(area.left() + at as f32 * (width + GAP), area.top()),
                vec2(width, area.height()),
            );
            self.pane_island(ui, shell, at, pane_area, &mut events, &mut targets);
        }
        for event in asked {
            self.side(shell, event);
        }
        self.view_events(shell, events);
        self.dragging(ui, &shell.look, &targets);
        self.job_bars(ui, &shell.look, area);
        window::edges(ui);
    }

    fn side(&mut self, shell: &mut Shell, event: Side) {
        let ctx = shell.ctx.clone();
        match event {
            Side::Go(path) => {
                if let Some(pane) = self.pane_mut() {
                    pane.navigate(path);
                }
            }
            Side::NewTab(path) => self.open_in_tab(&ctx, path),
            Side::Mount(volume) => {
                self.busy += 1;
                self.gio.mount_volume(volume);
            }
            Side::Server(uri) => {
                self.busy += 1;
                self.gio.mount_server(uri);
            }
            Side::AskServer => self.open_sheet(Sheet::server()),
            Side::Cloud(account) => {
                let point = account.mount_point(&system::home());
                if system::is_mounted(&point) {
                    if let Some(pane) = self.pane_mut() {
                        pane.navigate(point);
                    }
                    return;
                }
                self.busy += 1;
                self.gio.blocking(move || {
                    Some(match system::systemctl("start", &account.unit()) {
                        Ok(()) => giothread::Event::Open(point),
                        Err(error) => giothread::Event::Toast(format!(
                            "{}: {error}",
                            fmt("Can't connect {}", &account.name)
                        )),
                    })
                });
            }
            Side::Disconnect(account) => {
                // What is open under it is left first, so the unmount is not held up.
                let point = account.mount_point(&system::home());
                for pane in self.tabs.iter_mut().flat_map(|t| &mut t.panes) {
                    if pane.dir().starts_with(&point) {
                        pane.navigate(system::home());
                    }
                }
                self.busy += 1;
                self.gio.blocking(move || {
                    system::systemctl("stop", &account.unit())
                        .err()
                        .map(giothread::Event::Toast)
                });
            }
            Side::Eject(path) => {
                for pane in self.tabs.iter_mut().flat_map(|t| &mut t.panes) {
                    if pane.dir().starts_with(&path) {
                        pane.navigate(system::home());
                    }
                }
                self.gio.eject(path);
            }
            Side::Unpin(path) => {
                system::save_bookmarks(&bookmarks::remove(system::load_bookmarks(), &path));
                self.places_changed();
            }
        }
    }

    /// Opens what the window was started with.
    fn start(&mut self, shell: &mut Shell, launch: Launch) {
        let ctx = shell.ctx.clone();
        if let Some(question) = launch.choose {
            let chooser = Chooser::new(question);
            let folder = chooser.start();
            if chooser.question.modal || !chooser.question.parent.is_empty() {
                self.platform
                    .set_parent(&chooser.question.parent, chooser.question.modal);
            }
            self.chooser = Some(chooser);
            self.add_tab(&ctx, folder);
            return;
        }
        let folder = launch.folder.map(choose::path);
        let select: Vec<PathBuf> = launch.select.into_iter().map(choose::path).collect();
        self.add_tab(&ctx, folder.clone().unwrap_or_else(system::home));
        // With nothing to select, the information asked for is the folder's own.
        if launch.properties && select.is_empty() {
            if let Some(entry) = folder.and_then(Entry::at) {
                self.open_sheet(Sheet::properties(&ctx, vec![entry]));
            }
            return;
        }
        self.show_properties = launch.properties;
        if !select.is_empty() {
            if let Some(pane) = self.pane_mut() {
                pane.select_after_load(select);
            }
        }
    }
}

fn menu_line(line: actions::Line) -> widgets::MenuLine<'static, Act> {
    let keys = actions::shortcut(line.act);
    widgets::MenuLine {
        icon: line.icon,
        label: line.label,
        shortcut: if keys.is_empty() {
            String::new()
        } else {
            accel::label(keys, nodalix_base::spanish())
        },
        action: line.act,
    }
}

/// The view menu: how the files are shown and in what order.
fn view_menu(ui: &mut Ui, look: &Look, settings: Settings) -> Option<Act> {
    let tick = |on: bool| if on { "check" } else { "" };
    let views: Vec<widgets::MenuLine<'_, Act>> = [
        (View::List, "List", "list"),
        (View::Grid, "Grid", "grid"),
        (View::Columns, "Columns", "columns"),
    ]
    .into_iter()
    .map(|(view, label, icon)| {
        let mut line = menu_line(actions::Line {
            act: Act::Show(view),
            label: tr(label),
            icon,
            danger: false,
        });
        if settings.view == view {
            line.icon = "check";
        }
        line
    })
    .collect();
    let mut sorts: Vec<widgets::MenuLine<'_, Act>> = actions::SORTS
        .iter()
        .map(|&(key, label)| widgets::MenuLine {
            icon: tick(settings.sort == key),
            label: tr(label),
            shortcut: String::new(),
            action: Act::Sort(key),
        })
        .collect();
    sorts.push(widgets::MenuLine {
        icon: tick(settings.descending),
        label: tr("Reverse order"),
        shortcut: String::new(),
        action: Act::Descending,
    });
    let hidden = vec![widgets::MenuLine {
        icon: tick(settings.show_hidden),
        label: tr("Show hidden files"),
        shortcut: accel::label("<Control>H", nodalix_base::spanish()),
        action: Act::ShowHidden,
    }];
    let icon = match settings.view {
        View::List => "list",
        View::Grid => "grid",
        View::Columns => "columns",
    };
    widgets::menu_button(ui, look, icon, tr("View"), &[views, sorts, hidden])
}

impl Screen for Archivador {
    fn created(&mut self, context: &eframe::CreationContext<'_>, _shell: &mut Shell) {
        let window: Option<Arc<winit::window::Window>> = context.winit_window().cloned();
        self.platform = Platform::new(window);
    }

    fn open(&mut self, arguments: &[String], shell: &mut Shell) {
        let launch = arguments
            .first()
            .and_then(|a| serde_json::from_str::<Launch>(a).ok());
        if let Some(launch) = launch {
            self.start(shell, launch);
            // The dock can only request the same confirmation as the window.
            if arguments
                .get(1)
                .is_some_and(|arg| arg == "--confirm-empty-trash")
                && self.pane().is_some_and(Pane::is_in_trash)
            {
                self.ask_empty_for = self.pane().map(|pane| pane.id);
            }
        }
    }

    fn reply(&mut self, reply: nodalix_nui::Reply, shell: &mut Shell) {
        let ctx = shell.ctx.clone();
        match reply {
            nodalix_nui::Reply::Changed => {
                let now = ctx.input(|i| i.time);
                self.reload_at = Some(now + SETTLE);
                ctx.request_repaint_after(Duration::from_secs_f64(SETTLE));
            }
            nodalix_nui::Reply::Files(files) => {
                if let (Some(folder), Some(image)) = (self.picture_for.take(), files.first()) {
                    match sheets::set_picture(&folder, image) {
                        Ok(()) => self.card_done(shell, Done::Redraw),
                        Err(error) => self.say(&ctx, error.to_string()),
                    }
                }
            }
            nodalix_nui::Reply::Failed(_, error) => self.say(&ctx, error),
            nodalix_nui::Reply::Folder(_) => {}
        }
    }

    fn close(&mut self, shell: &mut Shell) -> bool {
        if self.chooser.is_some() {
            self.answer_chooser(shell, &choose::Answer::Cancelled);
            return true;
        }
        // Files being copied or moved are finished first, with the window out of the way.
        if !self.jobs.running.is_empty() {
            self.closing = true;
            shell
                .ctx
                .send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            return false;
        }
        true
    }

    fn ui(&mut self, ui: &mut Ui, shell: &mut Shell) {
        let ctx = shell.ctx.clone();
        if self.tabs.is_empty() {
            self.add_tab(&ctx, system::home());
        }
        let thumbs = self.thumbs.get_or_insert_with(|| Thumbs::new(&ctx));
        thumbs.receive(&ctx);
        self.receive(shell);
        for pane in self.tabs.iter_mut().flat_map(|t| &mut t.panes) {
            pane.poll();
        }
        // The action is enabled only after a non-empty listing has arrived.
        if let Some(id) = self.ask_empty_for {
            let pane = self.pane().filter(|p| p.id == id && p.is_in_trash());
            if !pane.is_some_and(Pane::is_loading) {
                let ready = pane.is_some();
                self.ask_empty_for = None;
                if ready {
                    self.act(shell, Act::EmptyTrash);
                }
            }
        }
        if self.show_properties {
            let selected = self.pane().map(Pane::selected).unwrap_or_default();
            if !selected.is_empty() {
                self.show_properties = false;
                self.open_sheet(Sheet::properties(&ctx, selected));
            }
        }
        self.keys(shell);
        self.draw(ui, shell);
        self.context_menu(ui, shell);
        self.cards(shell);
        if let Some((text, since)) = &self.toast {
            widgets::toast(&ctx, &shell.look, text, *since);
        }
        self.watch(shell);
        if self.closing && self.jobs.running.is_empty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn title(&self) -> String {
        match &self.chooser {
            Some(chooser) => chooser.title(),
            None => self
                .pane()
                .map_or_else(|| tr("Files").to_owned(), Pane::title),
        }
    }
}

#[cfg(test)]
mod tests;
