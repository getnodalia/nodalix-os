// SPDX-License-Identifier: GPL-3.0-or-later
//! A Terminal window: the tabs in the header, the terminals that share a tab, search, the menus
//! and everything asked before a program is ended.

use std::path::{Path, PathBuf};

use nodalix_nui::dialogs::{Dialog, Dialogs};
use nodalix_nui::ui::{self, Event, Id, Key, Modifiers, Ui, ViewportCommand};
use nodalix_nui::{accel, Screen, Shell};
use terminal_core::alacritty_terminal::vte::ansi::CursorShape;
use terminal_core::panes::{neighbour, Direction};
use terminal_core::session::{Notice, Options, Search, Session, Size, Start};
use terminal_core::split::Node;
use terminal_core::{cwd, shell as programs, zoom_step, Appearance, Launch, Settings};

use crate::i18n::tr;
use crate::view::{self, View};

mod draw;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Command {
    NewTab,
    NewWindow,
    CloseTab,
    ClosePane,
    SplitRight,
    SplitDown,
    Focus(Direction),
    Enlarge,
    Fullscreen,
    Copy,
    Paste,
    SelectAll,
    Find,
    FindNext,
    FindPrevious,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    NextTab,
    PreviousTab,
    Tab(usize),
    Palette,
    Preferences,
    Shortcuts,
    About,
}

/// Every shortcut has Ctrl+Shift, or keys no shell uses: the rest belong to the program.
const KEYS: &[(&str, Command)] = &[
    ("<Control><Shift>t", Command::NewTab),
    ("<Control><Shift>n", Command::NewWindow),
    ("<Control><Shift>w", Command::ClosePane),
    ("<Control><Shift>o", Command::SplitRight),
    ("<Control><Shift>e", Command::SplitDown),
    // Ctrl+Alt+Left and Right also change workspace in GNOME, so Ctrl+Shift works too.
    ("<Control><Shift>ArrowLeft", Command::Focus(Direction::Left)),
    (
        "<Control><Shift>ArrowRight",
        Command::Focus(Direction::Right),
    ),
    ("<Control><Shift>ArrowUp", Command::Focus(Direction::Up)),
    ("<Control><Shift>ArrowDown", Command::Focus(Direction::Down)),
    ("<Control><Alt>ArrowLeft", Command::Focus(Direction::Left)),
    ("<Control><Alt>ArrowRight", Command::Focus(Direction::Right)),
    ("<Control><Alt>ArrowUp", Command::Focus(Direction::Up)),
    ("<Control><Alt>ArrowDown", Command::Focus(Direction::Down)),
    ("<Control><Shift>Enter", Command::Enlarge),
    ("F11", Command::Fullscreen),
    ("<Control><Shift>c", Command::Copy),
    ("<Control><Shift>v", Command::Paste),
    ("<Control><Shift>a", Command::SelectAll),
    ("<Control><Shift>f", Command::Find),
    ("<Control><Shift>g", Command::FindNext),
    ("<Control><Shift>h", Command::FindPrevious),
    ("F3", Command::FindNext),
    ("<Shift>F3", Command::FindPrevious),
    ("<Control>Plus", Command::ZoomIn),
    ("<Control>Equals", Command::ZoomIn),
    ("<Control>Minus", Command::ZoomOut),
    ("<Control>0", Command::ZoomReset),
    ("<Control>PageDown", Command::NextTab),
    ("<Control>Tab", Command::NextTab),
    ("<Control>PageUp", Command::PreviousTab),
    ("<Control><Shift>Tab", Command::PreviousTab),
    ("<Control><Shift>p", Command::Palette),
    ("<Control>Comma", Command::Preferences),
    ("<Control>Questionmark", Command::Shortcuts),
    ("<Alt>1", Command::Tab(0)),
    ("<Alt>2", Command::Tab(1)),
    ("<Alt>3", Command::Tab(2)),
    ("<Alt>4", Command::Tab(3)),
    ("<Alt>5", Command::Tab(4)),
    ("<Alt>6", Command::Tab(5)),
    ("<Alt>7", Command::Tab(6)),
    ("<Alt>8", Command::Tab(7)),
    ("<Alt>9", Command::Tab(8)),
];

/// The command palette's list.
pub const COMMANDS: &[(&str, Command)] = &[
    ("New tab", Command::NewTab),
    ("New window", Command::NewWindow),
    ("Split right", Command::SplitRight),
    ("Split down", Command::SplitDown),
    ("Enlarge split", Command::Enlarge),
    ("Close split or tab", Command::ClosePane),
    ("Fullscreen", Command::Fullscreen),
    ("Copy", Command::Copy),
    ("Paste", Command::Paste),
    ("Select all", Command::SelectAll),
    ("Find", Command::Find),
    ("Next match", Command::FindNext),
    ("Previous match", Command::FindPrevious),
    ("Zoom in", Command::ZoomIn),
    ("Zoom out", Command::ZoomOut),
    ("Reset zoom", Command::ZoomReset),
    ("Next tab", Command::NextTab),
    ("Previous tab", Command::PreviousTab),
    ("Preferences", Command::Preferences),
    ("Keyboard shortcuts", Command::Shortcuts),
    ("About", Command::About),
];

pub struct Pane {
    pub id: u64,
    pub session: Session,
    view: View,
    /// What the program called itself.
    title: Option<String>,
    /// Started to run a command: a failure stays on screen to be read.
    holds_on_failure: bool,
}

impl Pane {
    /// The program's name for itself, else its folder, else the app's name.
    fn title(&self) -> String {
        if let Some(title) = self.title.as_ref().filter(|t| !t.is_empty()) {
            return title.clone();
        }
        match self.session.cwd() {
            Some(dir) => cwd::short_name(&dir, home().as_deref()),
            None => tr("Terminal").to_string(),
        }
    }
}

pub struct Tab {
    pub id: u64,
    /// Given on the command line, over what the program says.
    fixed_title: Option<String>,
    pub tree: Node,
    pub panes: Vec<Pane>,
    /// The pane that has, or last had, the keyboard.
    pub active: u64,
    /// Only the active pane is shown.
    pub zoomed: bool,
    /// Where each pane was drawn.
    places: Vec<(u64, ui::Rect)>,
}

impl Tab {
    pub fn pane(&self, id: u64) -> Option<&Pane> {
        self.panes.iter().find(|p| p.id == id)
    }

    pub fn current(&self) -> Option<&Pane> {
        self.pane(self.active)
    }

    pub fn title(&self) -> String {
        match (&self.fixed_title, self.current()) {
            (Some(title), _) => title.clone(),
            (None, Some(pane)) => pane.title(),
            (None, None) => tr("Terminal").to_string(),
        }
    }

    fn is_busy(&self) -> bool {
        self.panes.iter().any(|p| p.session.is_busy())
    }
}

/// The search bar under the header.
pub struct Find {
    pub query: String,
    pub search: Search,
    /// The keyboard is in its field, not in the terminal.
    typing: bool,
    /// The field has to take the keyboard.
    focus: bool,
}

/// The card over the window.
enum Sheet {
    Palette { query: String, chosen: usize },
    Preferences,
}

/// What a yes-or-no question was about.
#[derive(Clone, Copy)]
enum Ask {
    Tab(u64),
    Pane(u64, u64),
    Window,
}

struct Menu {
    at: ui::Pos2,
    link: Option<String>,
}

/// Opens another window, which starts in the folder given.
pub type NewWindow = Box<dyn Fn(&Path)>;

pub struct Terminal {
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub settings: Settings,
    file: Option<PathBuf>,
    /// The program a new tab runs.
    shell: Vec<String>,
    new_window: NewWindow,
    /// Of this window, over the size in the preferences.
    pub zoom: f64,
    pub find: Option<Find>,
    sheet: Option<Sheet>,
    dialogs: Dialogs<Ask>,
    menu: Option<Menu>,
    /// Ordered keyboard input waiting for the shortcut that changes its destination.
    deferred: Vec<Event>,
    ids: u64,
    /// The window is going: nothing more is asked or started.
    closing: bool,
    ctx: ui::Context,
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// A folder that exists, or the home folder.
fn existing_dir(dir: Option<&Path>) -> PathBuf {
    dir.filter(|d| d.is_dir())
        .map(Path::to_path_buf)
        .or_else(home)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// Another window is another Terminal: what one program does never stalls the others.
fn another_window(folder: &Path) {
    let started = std::env::current_exe().and_then(|exe| {
        std::process::Command::new(exe)
            .arg("--working-directory")
            .arg(folder)
            .spawn()
    });
    match started {
        // Waited for, so that it does not linger once closed.
        Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
        Err(error) => eprintln!("nodalix-terminal: {error}"),
    }
}

/// Whether the keys held are exactly the shortcut's: `consume_shortcut` would let Ctrl+Shift+T
/// pass for Ctrl+T, and a terminal must leave Ctrl+Shift+Minus to the program.
fn exactly(text: &str, key: Key, held: Modifiers) -> bool {
    accel::parse(text).is_some_and(|s| {
        let want = s.modifiers;
        s.logical_key == key
            && want.command == (held.command || held.ctrl)
            && want.alt == held.alt
            // Plus and the question mark need Shift to be typed at all.
            && (want.shift == held.shift || matches!(key, Key::Plus | Key::Questionmark))
    })
}

impl Terminal {
    pub fn new(shell: &mut Shell) -> Self {
        // Ctrl and plus zooms the text, not the whole window.
        shell.ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let file = Settings::path(
            std::env::var("XDG_CONFIG_HOME").ok().as_deref(),
            std::env::var("HOME").ok().as_deref(),
        );
        let program = programs::login_shell(std::env::var("SHELL").ok().as_deref());
        let this = Self::with(
            shell.ctx.clone(),
            file,
            vec![program.to_string_lossy().into_owned()],
            Box::new(another_window),
        );
        this.appearance(shell);
        this
    }

    /// `file` holds the preferences and `shell` is what a tab runs; tests give their own.
    pub fn with(
        ctx: ui::Context,
        file: Option<PathBuf>,
        shell: Vec<String>,
        new_window: NewWindow,
    ) -> Self {
        let settings = file
            .as_deref()
            .map_or_else(Settings::default, Settings::load);
        Self {
            tabs: Vec::new(),
            active: 0,
            settings,
            file,
            shell,
            new_window,
            zoom: 1.0,
            find: None,
            sheet: None,
            dialogs: Dialogs::default(),
            menu: None,
            deferred: Vec::new(),
            ids: 0,
            closing: false,
            ctx,
        }
    }

    fn appearance(&self, shell: &mut Shell) {
        let dark = match self.settings.appearance {
            Appearance::System => None,
            Appearance::Light => Some(false),
            Appearance::Dark => Some(true),
        };
        shell.look.force_dark(&self.ctx, dark);
    }

    fn options(&self) -> Options {
        Options {
            scrollback: self.settings.scrollback,
            cursor: match self.settings.cursor {
                terminal_core::CursorShape::Block => CursorShape::Block,
                terminal_core::CursorShape::Beam => CursorShape::Beam,
                terminal_core::CursorShape::Underline => CursorShape::Underline,
            },
            blink: self.settings.cursor_blink,
        }
    }

    fn id(&mut self) -> u64 {
        self.ids += 1;
        self.ids
    }

    fn pane(&mut self, dir: Option<&Path>, command: Option<Vec<String>>, shell: &Shell) -> Pane {
        let holds_on_failure = command.is_some();
        let start = Start {
            dir: existing_dir(dir),
            argv: command.unwrap_or_else(|| self.shell.clone()),
        };
        let ctx = self.ctx.clone();
        let session = Session::spawn(
            &start,
            self.options(),
            Size::default(),
            view::colors(&shell.look),
            move || ctx.request_repaint(),
        );
        Pane {
            id: self.id(),
            session,
            view: View::default(),
            title: None,
            holds_on_failure,
        }
    }

    fn add_tab(
        &mut self,
        dir: Option<&Path>,
        command: Option<Vec<String>>,
        title: Option<String>,
        shell: &Shell,
    ) {
        let pane = self.pane(dir, command, shell);
        let id = self.id();
        self.tabs.push(Tab {
            id,
            fixed_title: title,
            tree: Node::Pane(pane.id),
            active: pane.id,
            panes: vec![pane],
            zoomed: false,
            places: Vec::new(),
        });
        self.show_tab(self.tabs.len() - 1);
    }

    /// The folder of the shell in use.
    fn folder(&self) -> Option<PathBuf> {
        self.tabs.get(self.active)?.current()?.session.cwd()
    }

    pub fn show_tab(&mut self, at: usize) {
        if at >= self.tabs.len() {
            return;
        }
        self.active = at;
        if let Some(find) = &mut self.find {
            find.typing = false;
            find.search.current = None;
        }
    }

    fn step_tab(&mut self, by: isize) {
        let len = self.tabs.len() as isize;
        if len > 0 {
            self.show_tab((self.active as isize + by).rem_euclid(len) as usize);
        }
    }

    fn split(&mut self, side_by_side: bool, shell: &Shell) {
        if self.tabs.is_empty() {
            return;
        }
        let dir = self.folder();
        let pane = self.pane(dir.as_deref(), None, shell);
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        if tab.tree.split(tab.active, pane.id, side_by_side) {
            tab.zoomed = false;
            tab.active = pane.id;
            tab.panes.push(pane);
        }
    }

    fn move_focus(&mut self, direction: Direction) {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        tab.zoomed = false;
        // The layout as if nothing were enlarged, whatever was drawn last.
        let (places, _) = tab.tree.layout(
            terminal_core::panes::Rect {
                x: 0.0,
                y: 0.0,
                w: 1000.0,
                h: 1000.0,
            },
            8.0,
        );
        let Some(from) = places.iter().position(|(id, _)| *id == tab.active) else {
            return;
        };
        let rects: Vec<_> = places.iter().map(|(_, r)| *r).collect();
        if let Some(to) = neighbour(&rects, from, direction) {
            tab.active = places[to].0;
        }
    }

    // ----- closing -------------------------------------------------------------------------

    fn confirm(&mut self, heading: &str, body: &str, ask: Ask) {
        self.sheet = None;
        self.menu = None;
        self.dialogs.present(Dialog::Confirm {
            heading: heading.to_string(),
            body: body.to_string(),
            accept: tr("Close").to_string(),
            ask,
        });
    }

    /// Closes a tab, asking first when a program is running in it.
    pub fn close_tab(&mut self, tab: u64) {
        let Some(found) = self.tabs.iter().find(|t| t.id == tab) else {
            return;
        };
        if found.is_busy() {
            self.confirm(
                tr("Close this tab?"),
                tr("A program is still running in it. Closing ends it."),
                Ask::Tab(tab),
            );
        } else {
            self.remove_tab(tab);
        }
    }

    /// Closes the active pane of a split tab, or the tab when it has only one.
    fn close_pane(&mut self) {
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        let (tab_id, pane) = (tab.id, tab.active);
        if tab.panes.len() < 2 {
            self.close_tab(tab_id);
        } else if tab.current().is_some_and(|p| p.session.is_busy()) {
            self.confirm(
                tr("Close this split?"),
                tr("A program is still running in it. Closing ends it."),
                Ask::Pane(tab_id, pane),
            );
        } else {
            self.drop_pane(tab_id, pane);
        }
    }

    /// Takes a pane out; the tab goes with its last pane.
    fn drop_pane(&mut self, tab: u64, pane: u64) {
        let Some(found) = self.tabs.iter_mut().find(|t| t.id == tab) else {
            return;
        };
        if found.panes.len() < 2 {
            self.remove_tab(tab);
            return;
        }
        let Some(next) = found.tree.remove(pane) else {
            return;
        };
        found.zoomed = false;
        found.panes.retain(|p| p.id != pane);
        if found.active == pane {
            found.active = next;
        }
    }

    /// Takes a tab out; the window goes with its last tab.
    fn remove_tab(&mut self, tab: u64) {
        let Some(at) = self.tabs.iter().position(|t| t.id == tab) else {
            return;
        };
        self.tabs.remove(at);
        if self.tabs.is_empty() {
            self.closing = true;
            self.ctx.send_viewport_cmd(ViewportCommand::Close);
        } else if at < self.active || self.active >= self.tabs.len() {
            self.show_tab(self.active.saturating_sub(1));
        }
    }

    fn answer(&mut self, ask: Ask) {
        match ask {
            Ask::Tab(tab) => self.remove_tab(tab),
            Ask::Pane(tab, pane) => self.drop_pane(tab, pane),
            Ask::Window => {
                self.closing = true;
                self.ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }

    // ----- what the programs say ------------------------------------------------------------

    fn notices(&mut self) {
        let mut ended = Vec::new();
        for tab in &mut self.tabs {
            for pane in &mut tab.panes {
                for notice in pane.session.notices() {
                    match notice {
                        Notice::Title(title) => pane.title = title,
                        Notice::Copy(text) => self.ctx.copy_text(text),
                        Notice::Ended(code) if code != 0 && pane.holds_on_failure => {
                            let ended = tr("The program ended");
                            pane.session.note(&format!("\r\n[{ended} — {code}]\r\n"));
                        }
                        Notice::Ended(_) => ended.push((tab.id, pane.id)),
                    }
                }
            }
        }
        for (tab, pane) in ended {
            self.drop_pane(tab, pane);
        }
    }

    // ----- commands -------------------------------------------------------------------------

    pub fn run(&mut self, command: Command, shell: &mut Shell) {
        match command {
            Command::NewTab => {
                let dir = self.folder();
                self.add_tab(dir.as_deref(), None, None, shell);
            }
            Command::NewWindow => (self.new_window)(&existing_dir(self.folder().as_deref())),
            Command::CloseTab => {
                if let Some(id) = self.tabs.get(self.active).map(|t| t.id) {
                    self.close_tab(id);
                }
            }
            Command::ClosePane => self.close_pane(),
            Command::SplitRight => self.split(true, shell),
            Command::SplitDown => self.split(false, shell),
            Command::Focus(direction) => self.move_focus(direction),
            Command::Enlarge => {
                if let Some(tab) = self.tabs.get_mut(self.active) {
                    tab.zoomed = !tab.zoomed && tab.panes.len() > 1;
                }
            }
            Command::Fullscreen => {
                let now = self.ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                self.ctx
                    .send_viewport_cmd(ViewportCommand::Fullscreen(!now));
            }
            Command::Copy => {
                let text = self
                    .tabs
                    .get(self.active)
                    .and_then(Tab::current)
                    .and_then(|p| p.session.selection());
                if let Some(text) = text {
                    self.ctx.copy_text(text);
                }
            }
            // It comes back as a paste, to whatever has the keyboard.
            Command::Paste => self.ctx.send_viewport_cmd(ViewportCommand::RequestPaste),
            Command::SelectAll => {
                if let Some(pane) = self.tabs.get(self.active).and_then(Tab::current) {
                    pane.session.select_all();
                }
            }
            Command::Find => {
                let find = self.find.get_or_insert_with(|| Find {
                    query: String::new(),
                    search: Search::new(""),
                    typing: false,
                    focus: false,
                });
                find.typing = true;
                find.focus = true;
            }
            Command::FindNext => self.find_step(true),
            Command::FindPrevious => self.find_step(false),
            Command::ZoomIn => self.zoom = zoom_step(self.zoom, 1),
            Command::ZoomOut => self.zoom = zoom_step(self.zoom, -1),
            Command::ZoomReset => self.zoom = 1.0,
            Command::NextTab => self.step_tab(1),
            Command::PreviousTab => self.step_tab(-1),
            Command::Tab(at) => self.show_tab(at),
            Command::Palette => {
                self.sheet = Some(Sheet::Palette {
                    query: String::new(),
                    chosen: 0,
                });
            }
            Command::Preferences => self.sheet = Some(Sheet::Preferences),
            Command::Shortcuts => {
                self.sheet = None;
                self.dialogs
                    .present(Dialog::Shortcuts(crate::i18n::SECTIONS));
            }
            Command::About => {
                self.sheet = None;
                self.dialogs.present(Dialog::About {
                    name: tr("Terminal").to_string(),
                    comments: tr("A terminal for Nodalix.").to_string(),
                    version: env!("CARGO_PKG_VERSION"),
                    icon: "terminal",
                });
            }
        }
    }

    pub fn find_step(&mut self, down: bool) {
        let Some(find) = &mut self.find else { return };
        let Some(pane) = self.tabs.get(self.active).and_then(Tab::current) else {
            return;
        };
        pane.session.find(&mut find.search, down);
    }

    fn close_find(&mut self) {
        self.find = None;
    }

    /// A slow frame can contain typing on both sides of a tab or focus change.
    /// Let the current pane or field see the prefix before running the shortcut,
    /// and give its successor the suffix once it has taken focus.
    fn shortcut(&mut self, ui: &Ui) -> Option<Command> {
        let enabled = self.sheet.is_none() && !self.dialogs.is_open();
        let finding = self.find.is_some();
        let command = ui.input_mut(|i| {
            if !self.deferred.is_empty() {
                self.deferred.append(&mut i.events);
                i.events = std::mem::take(&mut self.deferred);
            }
            if !enabled {
                return None;
            }
            let (at, key, command) = i.events.iter().enumerate().find_map(|(at, event)| {
                let Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = event
                else {
                    return None;
                };
                KEYS.iter()
                    .find(|(text, command)| {
                        // F3 is the program's until there is a search to step through.
                        let wanted = finding || !(text.ends_with("F3") && is_step(*command));
                        wanted && exactly(text, *key, *modifiers)
                    })
                    .map(|(_, command)| (at, *key, *command))
            })?;
            let typing = |event: &Event| matches!(
                event,
                Event::Key { pressed: true, .. } | Event::Text(_) | Event::Ime(_)
                    | Event::Paste(_) | Event::Copy | Event::Cut
            );
            let before = i.events[..at].iter().any(typing);
            if !before {
                i.events.remove(at);
                // NodUI can deliver Alt+digit as Key followed by the same digit.
                if matches!(command, Command::Tab(_))
                    && matches!(i.events.get(at), Some(Event::Text(text)) if text == key.symbol_or_name())
                {
                    i.events.remove(at);
                }
            }
            if i.events[at..].iter().any(typing) {
                for event in i.events.split_off(at) {
                    if typing(&event) || matches!(event, Event::Key { .. }) {
                        self.deferred.push(event);
                    } else {
                        i.events.push(event);
                    }
                }
            }
            (!before).then_some(command)
        });
        if !self.deferred.is_empty() {
            ui.ctx().request_repaint();
        }
        command
    }

    /// The copy and paste keys for the fields: the window leaves them as plain keys, for the
    /// terminals.
    fn field_clipboard(&self, ui: &Ui) {
        let in_field = self.sheet.is_some()
            || self.dialogs.is_open()
            || self.find.as_ref().is_some_and(|f| f.typing);
        if !in_field {
            return;
        }
        let mut wanted = None;
        ui.input_mut(|i| {
            i.events.retain(|event| {
                let Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = event
                else {
                    return true;
                };
                if !(modifiers.command || modifiers.ctrl) || modifiers.alt || modifiers.shift {
                    return true;
                }
                wanted = match key {
                    Key::C => Some(ViewportCommand::RequestCopy),
                    Key::X => Some(ViewportCommand::RequestCut),
                    Key::V => Some(ViewportCommand::RequestPaste),
                    _ => return true,
                };
                false
            });
        });
        if let Some(command) = wanted {
            ui.ctx().send_viewport_cmd(command);
        }
    }

    /// Saves the preferences and hands them to the terminals open.
    fn apply_settings(&mut self, shell: &mut Shell) {
        self.settings = self.settings.clamped();
        if let Some(file) = &self.file {
            if let Err(error) = self.settings.save(file) {
                eprintln!("nodalix-terminal: {error}");
            }
        }
        let options = self.options();
        for pane in self.tabs.iter().flat_map(|t| &t.panes) {
            pane.session.configure(options);
        }
        self.appearance(shell);
    }

    fn launch(&mut self, launch: Launch, shell: &Shell) {
        self.add_tab(
            launch.working_dir.as_deref(),
            launch.command,
            launch.title,
            shell,
        );
    }
}

fn is_step(command: Command) -> bool {
    matches!(command, Command::FindNext | Command::FindPrevious)
}

impl Screen for Terminal {
    fn ui(&mut self, ui: &mut Ui, shell: &mut Shell) {
        self.notices();
        if self.tabs.is_empty() && !self.closing {
            self.add_tab(None, None, None, shell);
        }
        if let Some(command) = self.shortcut(ui) {
            self.run(command, shell);
        }
        self.field_clipboard(ui);
        // Enter must not end a program: a question about that is answered with its buttons.
        if self.dialogs.is_open() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
            self.dialogs.dismiss();
        }
        self.draw(ui, shell);
    }

    fn open(&mut self, arguments: &[String], shell: &mut Shell) {
        for launch in arguments.iter().filter_map(|a| Launch::decode(a)) {
            self.launch(launch, shell);
        }
    }

    fn close(&mut self, _shell: &mut Shell) -> bool {
        if self.closing || !self.tabs.iter().any(Tab::is_busy) {
            return true;
        }
        self.confirm(
            tr("Close this window?"),
            tr("A program is still running in a tab. Closing ends it."),
            Ask::Window,
        );
        false
    }

    fn title(&self) -> String {
        self.tabs
            .get(self.active)
            .map_or_else(|| tr("Terminal").to_string(), Tab::title)
    }
}

/// The identity of a terminal on screen, which the keyboard follows.
fn pane_id(pane: u64) -> Id {
    Id::unique(("terminal-pane", pane))
}
