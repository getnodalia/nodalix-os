// SPDX-License-Identifier: GPL-3.0-or-later
//! One bottom-layer surface per output. No exclusive zone or keyboard focus.
use crate::widgets::{
    Board, Kind, Layout,
    feeds::{Feed, Reply},
};
use nodalia_theme::Palette;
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
const WIDTH: u32 = 352;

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

fn save(layout: &Layout) -> io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let Some(file) = config() else {
        return Ok(());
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
    let result = writeln!(output, "{}", layout.encode()).and_then(|_| fs::rename(&tmp, file));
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
    screen: Screen,
    bounds: HashMap<Screen, Shape>,
    pages: HashMap<Screen, usize>,
    changed: bool,
    pending: Vec<Feed>,
    due: [u64; 5],
    tick: u64,
}

impl App for Desktop {
    const LASTS: bool = true;
    fn icons_changed(&mut self) {
        self.board.art.refresh();
        self.due[Feed::Catalog as usize] = 0;
    }
    fn turn_to(&mut self, screen: Screen) {
        self.screen = screen;
    }
    fn available(&mut self, screen: Screen, width: u32) {
        self.bounds.insert(
            screen,
            Shape {
                size: (width.clamp(1, WIDTH), 0),
                body: [0, 0, 1, 1],
                extra: None,
            },
        );
    }
    fn forget(&mut self, screen: Screen) {
        self.bounds.remove(&screen);
        self.pages.remove(&screen);
    }
    fn shape(&self) -> Option<Shape> {
        self.bounds.get(&self.screen).copied()
    }
    fn ui(&mut self, ui: &mut egui::Ui, palette: &Palette, _: Option<&wl_seat::WlSeat>) -> bool {
        let before = self.board.layout.clone();
        let editing = (self.board.editing, self.board.programs);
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
        if before != self.board.layout {
            if let Err(error) = save(&self.board.layout) {
                tracing::warn!(%error,"could not save widgets");
            }
            self.changed = true;
        }
        if editing != (self.board.editing, self.board.programs)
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
                        data.weather = weather;
                    }
                    Reply::Recent(files) => data.files = files,
                    Reply::Git(projects) => data.projects = projects,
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
        let timer = Timer::from_duration(Duration::ZERO);
        if let Err(error) = handle.insert_source(timer, move |_, (), host: &mut Host| {
            let tick = host.app.tick;
            let board = &mut host.app.board;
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
            ] {
                let due = &mut host.app.due[feed as usize];
                if !wanted(board, feed) {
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
                    std::thread::spawn(move || {
                        let _ = reply.send((feed, feed.read()));
                    });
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
            let running = board.focus.running();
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
        Feed::Recent => Kind::Recent,
        Feed::Git => Kind::Git,
        Feed::Gpu => Kind::Gpu,
        Feed::Catalog => return false,
    })
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let surface = Surface {
        namespace: "widgets",
        layer: Layer::Bottom,
        anchor: Anchor::LEFT | Anchor::TOP | Anchor::BOTTOM,
        width: WIDTH,
        height: 0,
        margin_bottom: 0,
        exclusive_zone: 0,
        keyboard: KeyboardInteractivity::None,
    };
    host::run_everywhere(surface, |_, _| {
        let mut desktop = Desktop::default();
        desktop.board.layout = Layout::initial();
        desktop.board.art.refresh();
        if let Some(text) = config().and_then(|file| fs::read_to_string(file).ok()) {
            desktop.board.layout = Layout::parse(&text);
        }
        desktop
    })
}
