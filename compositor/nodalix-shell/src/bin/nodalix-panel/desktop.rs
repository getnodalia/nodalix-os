// SPDX-License-Identifier: GPL-3.0-or-later
//! One bottom-layer surface per output. No exclusive zone or keyboard focus.
use crate::widgets::{Board, Kind, Layout};
use nodalia_theme::Palette;
use nodalix_shell::{
    host::{self, App, Screen, Shape, Surface},
    toolkit::{
        reexports::{
            calloop::{
                LoopHandle,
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
    changed: bool,
}

impl App for Desktop {
    const LASTS: bool = true;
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
    }
    fn shape(&self) -> Option<Shape> {
        self.bounds.get(&self.screen).copied()
    }
    fn ui(&mut self, ui: &mut egui::Ui, palette: &Palette, _: Option<&wl_seat::WlSeat>) -> bool {
        let before = self.board.layout.clone();
        let editing = self.board.editing;
        let (body, launch) = self.board.show(
            ui,
            palette,
            chrono::Local::now().date_naive(),
            Instant::now(),
        );
        if let Some(name) = launch {
            nodalix_shell::launch(&[name.into()]);
        }
        if before != self.board.layout {
            if let Err(error) = save(&self.board.layout) {
                tracing::warn!(%error,"could not save widgets");
            }
            self.changed = true;
        }
        self.changed |= editing != self.board.editing;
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
        let mut tick = 0_u32;
        let timer = Timer::from_duration(Duration::ZERO);
        if let Err(error) = handle.insert_source(timer, move |_, (), host: &mut Host| {
            let board = &mut host.app.board;
            let visible =
                !board.layout.folded && !board.editing && board.layout.order.contains(&Kind::Usage);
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
            tick = tick.wrapping_add(1);
            TimeoutAction::ToDuration(Duration::from_secs(1))
        }) {
            tracing::warn!(%error,"widget timer unavailable");
        }
    }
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
        if let Some(text) = config().and_then(|file| fs::read_to_string(file).ok()) {
            desktop.board.layout = Layout::parse(&text);
        }
        desktop
    })
}
