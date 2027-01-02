// SPDX-License-Identifier: GPL-3.0-or-later
//! One bottom-layer surface per output. No exclusive zone or keyboard focus.
use crate::widgets::{
    Board, Kind, Layout,
    feeds::{Feed, Reply},
    policy::{Managed, Status},
};
use crate::workspaces::{Observer, WorkspaceList};
use nodalia_theme::Palette;
use nodalix_shell::spaces::{Book, Mode};
use nodalix_shell::{
    host::{self, App, Screen, Shape, Surface},
    toolkit::{
        reexports::{
            calloop::{
                LoopHandle,
                channel::{self, Event},
                timer::{TimeoutAction, Timer},
            },
            client::protocol::wl_seat,
        },
        shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer},
    },
};
use std::{
    collections::HashMap,
    fs,
    io::{self, Write},
    path::PathBuf,
    time::{Duration, Instant},
};

type Host = host::Host<Desktop>;

fn config() -> Option<PathBuf> {
    let path = |key| {
        std::env::var_os(key)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    Some(
        path("XDG_CONFIG_HOME")
            .or_else(|| path("HOME").map(|p| p.join(".config")))?
            .join("nodalix/widgets"),
    )
}

pub(super) fn save(name: &str, text: &str) -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let Some(file) = config().map(|p| p.with_file_name(name)) else {
        return Err(io::Error::other("no configuration directory"));
    };
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    let mut output = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    let result = writeln!(output, "{text}").and_then(|_| fs::rename(&tmp, file));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

fn finished() {
    std::thread::spawn(|| {
        let send = || -> zbus::Result<()> {
            let hints = HashMap::<String, zbus::zvariant::OwnedValue>::new();
            zbus::blocking::Connection::session()?.call_method(
                Some("org.freedesktop.Notifications"),
                "/org/freedesktop/Notifications",
                Some("org.freedesktop.Notifications"),
                "Notify",
                &(
                    "Nodalix",
                    0u32,
                    "",
                    "Concentración",
                    "Sesión terminada. Tómate un descanso.",
                    Vec::<String>::new(),
                    hints,
                    -1_i32,
                ),
            )?;
            Ok(())
        };
        if let Err(error) = send() {
            tracing::warn!(%error,"focus notification unavailable");
        }
    });
}

#[derive(Default)]
struct Desktop {
    board: Board,
    workspaces: WorkspaceList,
    book: Book,
    mode: Option<Mode>,
    docks: Option<std::sync::mpsc::Sender<u32>>,
    modified: Option<std::time::SystemTime>,
    screen: Screen,
    bounds: HashMap<Screen, Shape>,
    managed: Managed,
    checking: bool,
    check_at: u64,
    pages: HashMap<Screen, usize>,
    changed: bool,
    pending: Vec<Feed>,
    projects: Option<channel::Sender<(&'static str, String)>>,
    due: [u64; 6],
    tick: u64,
}

impl Observer for Desktop {
    fn spaces(&mut self) -> &mut WorkspaceList {
        &mut self.workspaces
    }
    fn switched(&mut self, number: usize) {
        self.board.workspace = number;
        self.apply();
    }
}

fn modified() -> Option<std::time::SystemTime> {
    config()?
        .with_file_name("spaces.json")
        .metadata()
        .ok()?
        .modified()
        .ok()
}

impl Desktop {
    fn apply(&mut self) {
        let selected = self.book.assigned(self.board.workspace);
        if self.mode.as_ref() == Some(selected) {
            return;
        }
        let same_file = self
            .mode
            .as_ref()
            .is_some_and(|mode| mode.file() == selected.file());
        if !same_file {
            let text = config()
                .and_then(|path| fs::read_to_string(path.with_file_name(selected.file())).ok());
            self.board.layout = text.map_or_else(Layout::initial, |text| Layout::parse(&text));
        }
        let profile = crate::widgets::PROFILES[selected.template];
        self.board.layout.select(profile);
        self.board.custom = (selected.id > 3).then(|| selected.name.clone());
        self.board.editing = false;
        self.board.programs = false;
        self.board.settings = false;
        self.board.transport = None;
        self.board.page = 0;
        self.pages.clear();
        if self.mode.as_ref().map_or(1, |m| m.id) != selected.id {
            self.board.change = crate::widgets::policy::Change {
                power: true,
                banners: true,
            };
            self.board.applying = true;
        }
        self.changed = true;
        if let Some(tx) = &self.docks {
            let _ = tx.send(selected.dock());
        }
        self.mode = Some(selected.clone());
    }

    fn replace(&mut self, book: Book, stamp: Option<std::time::SystemTime>) {
        if self.book.lock.weather != book.lock.weather {
            self.due[Feed::Weather as usize] = 0;
            if !book.lock.weather {
                let _ = save("lock-weather", "");
            }
        }
        self.book = book;
        self.modified = stamp;
        self.apply();
    }

    fn reload(&mut self) {
        let stamp = modified();
        if stamp != self.modified
            && let Ok(book) = Book::load()
        {
            self.replace(book, stamp);
        }
    }

    fn choose(&mut self, id: u32) -> io::Result<()> {
        // Preserve other assignments and lock edits. Never replace an unreadable
        // file with the defaults we use to keep the desktop operational.
        let mut book = Book::load()?;
        book.assignments.insert(self.board.workspace, id);
        save("spaces.json", &book.encode())?;
        self.replace(book, modified());
        Ok(())
    }
}

impl App for Desktop {
    const LASTS: bool = true;
    const APP_ICONS: bool = true;
    fn icons_changed(&mut self) {
        self.board.art.refresh();
        self.due[Feed::Catalog as usize] = 0;
    }
    fn turn_to(&mut self, screen: Screen) {
        self.screen = screen;
        self.bounds.entry(screen).or_insert(Shape {
            size: (0, 0),
            body: [0, 0, 1, 1],
            extra: None,
        });
    }
    fn forget(&mut self, screen: Screen) {
        self.bounds.remove(&screen);
        self.pages.remove(&screen);
    }
    fn islands(&self) -> &[[i32; 4]] {
        &self.board.islands
    }
    fn shape(&self) -> Option<Shape> {
        self.bounds.get(&self.screen).copied()
    }
    fn ui(&mut self, ui: &mut egui::Ui, palette: &Palette, _: Option<&wl_seat::WlSeat>) -> bool {
        let before = self.board.layout.clone();
        let editing = (self.board.editing, self.board.programs, self.board.settings);
        self.board.page = self.pages.get(&self.screen).copied().unwrap_or_default();
        let (body, launch) = self.board.show(
            ui,
            palette,
            chrono::Local::now().date_naive(),
            Instant::now(),
        );
        if let Some(args) = launch {
            nodalix_shell::launch(&args);
        }
        if let Some(request) = self.board.actions.request.take()
            && let Some(sender) = self.projects.clone()
        {
            self.board.actions.busy = Some(request.id.clone());
            self.board.actions.notice = None;
            std::thread::spawn(move || {
                let result = request.run();
                let _ = sender.send((result.err().unwrap_or(""), request.id));
            });
        }
        if let Some(id) = self.board.requested.take() {
            // Recover the old layout before switching away from a custom file.
            self.board.layout = before.clone();
            if let Err(error) = self.choose(id) {
                tracing::warn!(%error,"could not save the mode");
            }
        } else if before != self.board.layout {
            let file = self.book.assigned(self.board.workspace).file();
            if let Err(error) = save(&file, &self.board.layout.encode()) {
                tracing::warn!(%error,"could not save widgets");
            }
            self.changed = true;
        }
        if editing != (self.board.editing, self.board.programs, self.board.settings)
            || before.profile != self.board.layout.profile
        {
            self.pages.clear();
            self.changed = true;
        }
        self.pages.insert(self.screen, self.board.page);
        let area = body.intersect(ui.max_rect());
        if let Some(shape) = self.bounds.get_mut(&self.screen) {
            shape.body = [
                area.left() as i32,
                area.top() as i32,
                area.width().ceil() as i32,
                area.height().ceil() as i32,
            ];
        }
        true
    }
    fn watch(&mut self, handle: &LoopHandle<'static, Host>) {
        let (tx, rx) = std::sync::mpsc::channel::<u32>();
        self.docks = Some(tx);
        std::thread::spawn(move || {
            while let Ok(first) = rx.recv() {
                let id = rx.try_iter().last().unwrap_or(first);
                if !nodalix_shell::pins::activate(id) {
                    tracing::warn!(id, "could not activate the selected dock");
                }
            }
        });
        self.apply();
        let (sender, events) = channel::channel::<(&'static str, String)>();
        if let Err(error) = handle.insert_source(events, |event, (), host: &mut Host| {
            if let Event::Msg((msg, id)) = event {
                let actions = &mut host.app.board.actions;
                actions.busy = None;
                if !msg.is_empty() {
                    actions.notice = Some((id, msg, Instant::now()));
                }
                host.app.due[Feed::Recent as usize] = 0;
                host.redraw();
            }
        }) {
            tracing::warn!(%error,"desktop project actions unavailable");
        } else {
            self.projects = Some(sender);
        }
        let (sender, results) = channel::channel();
        if let Err(error) = handle.insert_source(results, |event, (), host: &mut Host| {
            if let Event::Msg((kind, reply)) = event {
                host.app.pending.retain(|other| *other != kind);
                let board = &mut host.app.board;
                if !wanted(board, kind) && !matches!(kind, Feed::Catalog | Feed::Weather) {
                    return;
                }
                let data = &mut board.data;
                match reply {
                    Reply::Catalog(programs) => data.apps = programs,
                    Reply::Weather(weather) => {
                        host.app.due[Feed::Weather as usize] =
                            host.app.tick + if weather.hours.is_empty() { 60 } else { 900 };
                        if host.app.book.lock.weather {
                            let summary = weather
                                .hours
                                .first()
                                .map(|hour| {
                                    format!("{}  ·  {}", hour.temperature, weather.description)
                                })
                                .unwrap_or_default();
                            if let Err(error) = save("lock-weather", &summary) {
                                tracing::warn!(%error,"could not cache weather");
                            }
                        }
                        data.weather = weather;
                    }
                    Reply::Recent(files) => data.files = files,
                    Reply::Git(projects) => data.projects = projects,
                    Reply::Players(players) => data.players = players,
                    Reply::Gpu(sample) => {
                        if let Some(busy) = sample.as_ref().and_then(|gpu| gpu.busy) {
                            if board.gpu_samples.len() >= 40 {
                                board.gpu_samples.pop_front();
                            }
                            board.gpu_samples.push_back(busy as f32 / 100.);
                        } else {
                            board.gpu_samples.clear();
                        }
                        data.gpu = sample;
                    }
                }
                host.redraw();
            }
        }) {
            tracing::warn!(%error,"desktop providers unavailable");
        }
        let (send_status, updates) = channel::channel::<(Managed, Status)>();
        if let Err(error) = handle.insert_source(updates, |event, (), host: &mut Host| {
            if let Event::Msg((managed, status)) = event {
                host.app.managed = managed;
                host.app.checking = false;
                if host.app.board.status != status || host.app.board.applying {
                    host.app.board.status = status;
                    host.app.board.applying = host.app.board.change.any();
                    host.redraw();
                }
            }
        }) {
            tracing::warn!(%error,"desktop profile controls unavailable");
        }
        let timer = Timer::from_duration(Duration::ZERO);
        if let Err(error) = handle.insert_source(timer, move |_, (), host: &mut Host| {
            host.app.reload();
            let tick = host.app.tick;
            let board = &mut host.app.board;
            // Serialize transitions and coalesce rapid profile switches. No D-Bus
            // request or command blocks the frame that handles a pointer event.
            if !host.app.checking && (board.change.any() || tick >= host.app.check_at) {
                let plan = board.layout.plans[board.layout.profile as usize];
                let change = std::mem::take(&mut board.change);
                let before = host.app.managed;
                host.app.check_at = tick
                    + if plan.mode == crate::widgets::policy::Mode::System {
                        60
                    } else {
                        20
                    };
                host.app.checking = true;
                let sender = send_status.clone();
                std::thread::spawn(move || {
                    let result = before.apply(plan, change, |state| {
                        save("widget-overrides", &state.encode()).is_ok()
                    });
                    let _ = sender.send(result);
                });
            }
            let visible =
                !board.layout.folded && !board.editing && board.layout.order.contains(&Kind::Usage);
            // At most one outstanding request of each kind, shared across
            // monitors. A slow forecast cannot starve the UI or the GPU.
            for (feed, every) in [
                (Feed::Catalog, 60),
                (Feed::Weather, 900),
                (Feed::Recent, 15),
                (Feed::Git, 20),
                (Feed::Gpu, 3),
                (Feed::Players, 3),
            ] {
                let due = &mut host.app.due[feed as usize];
                if feed == Feed::Players && board.transport.is_some() {
                    *due = 0;
                }
                let lock_weather = feed == Feed::Weather && host.app.book.lock.weather;
                if !lock_weather && !wanted(board, feed) {
                    if feed == Feed::Players {
                        board.data.players.clear();
                        board.transport = None;
                    }
                    if !matches!(feed, Feed::Catalog | Feed::Weather) {
                        *due = 0;
                    }
                    if feed == Feed::Recent {
                        board.data.files.clear();
                    }
                    if feed == Feed::Gpu {
                        board.gpu_samples.clear();
                        board.data.gpu = None;
                    }
                } else if tick >= *due && !host.app.pending.contains(&feed) {
                    host.app.pending.push(feed);
                    *due = tick + every;
                    let reply = sender.clone();
                    let services = if feed == Feed::Players {
                        board.players()
                    } else {
                        vec![]
                    };
                    let action = if feed == Feed::Players {
                        board.transport.take()
                    } else {
                        None
                    };
                    std::thread::spawn(move || {
                        let _ = reply.send((feed, feed.read(action, services)));
                    });
                }
            }
            if !board.editing && !board.layout.folded {
                if board.layout.order.contains(&Kind::Traffic) && tick.is_multiple_of(3) {
                    board.network = fs::read_to_string("/proc/net/dev")
                        .ok()
                        .and_then(|text| crate::widgets::traffic(&text));
                    host.app.changed = true;
                }
                if board.layout.order.contains(&Kind::Charge) && tick.is_multiple_of(15) {
                    board.charge = nodalix_shell::battery::battery(std::path::Path::new(
                        nodalix_shell::battery::SUPPLIES,
                    ));
                    host.app.changed = true;
                }
            }
            let sample = visible && tick.is_multiple_of(3);
            if sample {
                board.history.record(
                    &fs::read_to_string("/proc/stat").unwrap_or_default(),
                    &fs::read_to_string("/proc/meminfo").unwrap_or_default(),
                );
            } else if !visible && !board.history.ram.is_empty() {
                board.history = Default::default();
            }
            let running = board.focus.running()
                || (board.stopwatch.running()
                    && !board.editing
                    && board.layout.order.contains(&Kind::Stopwatch));
            if board.focus.finish(Instant::now()) {
                finished();
            }
            if sample || running || tick.is_multiple_of(30) || host.app.changed {
                host.app.changed = false;
                host.redraw();
            }
            host.app.tick = tick.wrapping_add(1);
            TimeoutAction::ToDuration(Duration::from_secs(1))
        }) {
            tracing::warn!(%error,"widget timer unavailable");
        }
    }
}

fn wanted(board: &Board, feed: Feed) -> bool {
    if board.layout.folded {
        return false;
    }
    if feed == Feed::Catalog {
        return board.editing
            || board
                .layout
                .order
                .iter()
                .any(|k| matches!(k, Kind::Shelf | Kind::App(_)));
    }
    if board.editing {
        return false;
    }
    board.layout.order.contains(&match feed {
        Feed::Weather => Kind::Weather,
        Feed::Recent if board.needs_files() => return true,
        Feed::Recent => Kind::Recent,
        Feed::Players => return !board.players().is_empty(),
        Feed::Git if board.needs_git() => return true,
        Feed::Git => Kind::Git,
        Feed::Gpu => Kind::Gpu,
        Feed::Catalog => return false,
    })
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let surface = Surface {
        namespace: "widgets",
        layer: Layer::Bottom,
        anchor: Anchor::LEFT | Anchor::RIGHT | Anchor::TOP | Anchor::BOTTOM,
        width: 0,
        height: 0,
        margin_bottom: 0,
        exclusive_zone: 0,
        keyboard: KeyboardInteractivity::None,
    };
    host::run_everywhere(surface, |globals, queue| {
        let mut desktop = Desktop {
            workspaces: WorkspaceList::bind(globals, queue),
            modified: modified(),
            book: Book::load().unwrap_or_default(),
            ..Default::default()
        };
        desktop.board.art.refresh();
        if let Some(text) =
            config().and_then(|p| fs::read_to_string(p.with_file_name("widget-overrides")).ok())
        {
            desktop.managed = Managed::parse(&text);
        }
        if desktop.modified.is_none()
            && let Some(text) = config().and_then(|file| fs::read_to_string(file).ok())
        {
            desktop
                .book
                .assignments
                .insert(0, Layout::parse(&text).profile as u32 + 1);
            let _ = save("spaces.json", &desktop.book.encode());
            desktop.modified = modified();
        }
        desktop
    })
}
