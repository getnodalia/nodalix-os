//! Displays: resolution, refresh rate, scale, orientation, which screen is the main one and where
//! the screens sit (drag them), through mutter's `DisplayConfig`. A change is applied for a few
//! seconds first and kept only if the person confirms it, so a setting the screen cannot show
//! never strands them. All the rules about what is a valid layout are in `ajustes-core`.

use std::collections::HashMap;

use ajustes_core::displays::{Config, Logical, Mode, Monitor};
use gio::prelude::*;
use glib::variant::ToVariant;
use nodalix_nui::dialogs::{heading, sheet};
use nodalix_nui::theme::Look;
use nodalix_nui::ui::{self, pos2, vec2, CornerRadius, Id, Rect, Sense, Stroke, Ui, WidgetInfo};

use crate::app::{Cx, Page};
use crate::bg::{Bg, Live};
use crate::bus;
use crate::gs::{self, Gs};
use crate::i18n::tr;
use crate::kit;

const MUTTER: &str = "org.gnome.Mutter.DisplayConfig";
const MUTTER_PATH: &str = "/org/gnome/Mutter/DisplayConfig";
const COLOR: &str = "org.gnome.settings-daemon.plugins.color";
const CONFIRM_SECONDS: f64 = 20.0;
const ORIENTATIONS: [&str; 4] = [
    "Landscape",
    "Portrait (rotated left)",
    "Landscape (flipped)",
    "Portrait (rotated right)",
];

/// A value of an `a{sv}` dictionary.
fn lookup(dict: &glib::Variant, key: &str) -> Option<glib::Variant> {
    glib::VariantDict::new(Some(dict)).lookup_value(key, None)
}

fn text(v: &glib::Variant, i: usize) -> String {
    v.try_child_value(i)
        .and_then(|v| v.str().map(str::to_owned))
        .unwrap_or_default()
}

/// The configuration in mutter's `GetCurrentState` reply
/// `(u, a((ssss)a(siiddada{sv})a{sv}), a(iiduba(ssss)a{sv}), a{sv})`. What does not parse is left
/// out, so a changed API shows fewer screens, not a crash.
pub fn parse_state(state: &glib::Variant) -> Option<Config> {
    let serial = state.try_child_value(0)?.get::<u32>()?;
    let mut monitors = Vec::new();
    for monitor in state.try_child_value(1)?.iter() {
        let ids = monitor.try_child_value(0)?;
        let connector = text(&ids, 0);
        let name = monitor
            .try_child_value(2)
            .and_then(|p| lookup(&p, "display-name"))
            .and_then(|v| v.str().map(str::to_owned))
            .unwrap_or_else(|| {
                format!("{} {}", text(&ids, 1), text(&ids, 2))
                    .trim()
                    .to_owned()
            });
        let mut modes = Vec::new();
        for m in monitor.try_child_value(1)?.iter() {
            let props = m.try_child_value(6);
            let flag = |key: &str| {
                props
                    .as_ref()
                    .and_then(|p| lookup(p, key))
                    .and_then(|v| v.get::<bool>())
                    .unwrap_or(false)
            };
            let mode = Mode {
                id: text(&m, 0),
                width: m.try_child_value(1)?.get::<i32>()?,
                height: m.try_child_value(2)?.get::<i32>()?,
                refresh: m.try_child_value(3)?.get::<f64>()?,
                scales: m.try_child_value(5)?.get::<Vec<f64>>().unwrap_or_default(),
                preferred: flag("is-preferred"),
                variable: props
                    .as_ref()
                    .and_then(|p| lookup(p, "refresh-rate-mode"))
                    .and_then(|v| v.str().map(|s| s == "variable"))
                    .unwrap_or(false),
            };
            // The mode in use is remembered by the screen that shows it, below.
            if flag("is-current") {
                modes.push((mode, true));
            } else {
                modes.push((mode, false));
            }
        }
        monitors.push((
            Monitor {
                connector,
                name,
                modes: modes.iter().map(|(m, _)| m.clone()).collect(),
            },
            modes.into_iter().find(|(_, c)| *c).map(|(m, _)| m.id),
        ));
    }
    let mut logicals = Vec::new();
    for l in state.try_child_value(2)?.iter() {
        let mut shown = Vec::new();
        for ids in l.try_child_value(5)?.iter() {
            let connector = text(&ids, 0);
            let Some((_, Some(mode))) = monitors.iter().find(|(m, _)| m.connector == connector)
            else {
                continue;
            };
            shown.push((connector, mode.clone()));
        }
        if shown.is_empty() {
            continue;
        }
        logicals.push(Logical {
            x: l.try_child_value(0)?.get::<i32>()?,
            y: l.try_child_value(1)?.get::<i32>()?,
            scale: l.try_child_value(2)?.get::<f64>()?,
            transform: l.try_child_value(3)?.get::<u32>()?,
            primary: l.try_child_value(4)?.get::<bool>()?,
            monitors: shown,
        });
    }
    Some(Config {
        serial,
        monitors: monitors.into_iter().map(|(m, _)| m).collect(),
        logicals,
    })
}

/// What `ApplyMonitorsConfig` takes: `(u serial, u method, a(iiduba(ssa{sv})), a{sv})`.
fn apply_arguments(config: &Config, serial: u32, method: u32) -> glib::Variant {
    let empty = || HashMap::<String, glib::Variant>::new().to_variant();
    let logicals = config.logicals.iter().map(|l| {
        let monitors = l.monitors.iter().map(|(connector, mode)| {
            glib::Variant::tuple_from_iter([connector.to_variant(), mode.to_variant(), empty()])
        });
        glib::Variant::tuple_from_iter([
            l.x.to_variant(),
            l.y.to_variant(),
            l.scale.to_variant(),
            l.transform.to_variant(),
            l.primary.to_variant(),
            glib::Variant::array_from_iter_with_type(
                glib::VariantTy::new("(ssa{sv})").expect("a valid type"),
                monitors,
            ),
        ])
    });
    glib::Variant::tuple_from_iter([
        serial.to_variant(),
        method.to_variant(),
        glib::Variant::array_from_iter_with_type(
            glib::VariantTy::new("(iiduba(ssa{sv}))").expect("a valid type"),
            logicals,
        ),
        empty(),
    ])
}

const MUTTER_SETTINGS: &str = "org.gnome.mutter";
const VRR_FEATURE: &str = "variable-refresh-rate";

/// Whether adaptive sync is among the desktop's experimental features.
fn experimental_vrr(g: &Gs) -> bool {
    g.settings()
        .strv("experimental-features")
        .iter()
        .any(|f| f == VRR_FEATURE)
}

/// Adds or removes adaptive sync among the desktop's experimental features, leaving the rest.
fn set_experimental_vrr(g: &Gs, on: bool) {
    let mut features: Vec<String> = g
        .settings()
        .strv("experimental-features")
        .iter()
        .map(|f| f.to_string())
        .filter(|f| f != VRR_FEATURE)
        .collect();
    if on {
        features.push(VRR_FEATURE.to_owned());
    }
    let features: Vec<&str> = features.iter().map(String::as_str).collect();
    let _ = g.settings().set_strv("experimental-features", features);
}

/// `60 Hz`, `59.94 Hz`: the rate without a decimal part when it has none.
fn rate_text(refresh: f64) -> String {
    let rounded = (refresh * 100.0).round() / 100.0;
    if (rounded - rounded.round()).abs() < 0.005 {
        format!("{} Hz", rounded.round() as i64)
    } else {
        format!("{rounded} Hz")
    }
}

/// How the canvas maps desktop pixels to widget pixels: `(scale, origin x, origin y)`.
fn view(config: &Config, width: f64, height: f64) -> (f64, f64, f64) {
    let pad = 14.0;
    let (mut right, mut bottom) = (1, 1);
    for i in 0..config.logicals.len() {
        let (w, h) = config.size(i);
        right = right.max(config.logicals[i].x + w);
        bottom = bottom.max(config.logicals[i].y + h);
    }
    // Room around the layout, so a screen can be dragged out to any side.
    let k = ((width - 2.0 * pad) / f64::from(right) / 1.6)
        .min((height - 2.0 * pad) / f64::from(bottom) / 1.6)
        .max(0.01);
    let ox = (width - f64::from(right) * k) / 2.0;
    let oy = (height - f64::from(bottom) * k) / 2.0;
    (k, ox, oy)
}

#[derive(Default)]
struct State {
    /// What mutter reported last, and a number that changes with it.
    loaded: Option<(u64, Config)>,
    /// The screens could not be read.
    failed: bool,
    reads: u64,
    /// The layout on trial and the one to go back to, waiting for the person.
    trial: Option<Trial>,
    busy: bool,
}

#[derive(Clone)]
struct Trial {
    edited: Config,
    original: Config,
    /// Which confirmation this is, so each sheet starts fresh.
    turn: u64,
}

async fn current() -> Option<Config> {
    let connection = bus::session().await?;
    let reply = bus::call(
        &connection,
        MUTTER,
        MUTTER_PATH,
        MUTTER,
        "GetCurrentState",
        None,
    )
    .await
    .ok()?;
    parse_state(&reply)
}

/// Reads mutter's state again; the screens may have changed by themselves.
async fn load(live: &Live<State>) {
    let state = current().await;
    live.set(|s| match state {
        Some(config) if !config.logicals.is_empty() => {
            s.reads += 1;
            s.loaded = Some((s.reads, config));
            s.failed = false;
        }
        _ => {
            s.loaded = None;
            s.failed = true;
        }
    });
}

/// Applies `config` as `method` (1 for a trial, 2 to keep) with the serial mutter gave.
async fn send(config: &Config, method: u32) -> Result<(), String> {
    let connection = bus::session()
        .await
        .ok_or_else(|| tr("The screens could not be read").to_owned())?;
    let args = apply_arguments(config, config.serial, method);
    bus::call(
        &connection,
        MUTTER,
        MUTTER_PATH,
        MUTTER,
        "ApplyMonitorsConfig",
        Some(&args),
    )
    .await
    .map(|_| ())
    .map_err(|mut e| {
        gio::DBusError::strip_remote_error(&mut e);
        e.message().to_owned()
    })
}

fn try_out(live: &Live<State>, edited: Config, original: Config) {
    live.set(|s| s.busy = true);
    live.run(move |live| async move {
        match send(&edited, 1).await {
            Err(error) => {
                live.bg.toast(error);
                live.set(|s| s.busy = false);
            }
            Ok(()) => live.set(|s| {
                s.reads += 1;
                s.trial = Some(Trial {
                    edited,
                    original,
                    turn: s.reads,
                });
            }),
        }
    });
}

/// Keeps the layout on trial or goes back.
fn finish(live: &Live<State>, trial: Trial, keep: bool) {
    live.set(|s| s.trial = None);
    live.run(move |live| async move {
        // A new serial after the change; the next call must carry it.
        let fresh = current().await;
        let serial = fresh.as_ref().map_or(trial.edited.serial, |c| c.serial);
        let target = if keep { &trial.edited } else { &trial.original };
        let outcome = send(
            &Config {
                serial,
                ..target.clone()
            },
            if keep { 2 } else { 1 },
        )
        .await;
        if let Err(error) = outcome {
            live.bg.toast(error);
        }
        load(&live).await;
        live.set(|s| s.busy = false);
    });
}

/// Goes back before the window is gone: the background thread would end with it.
fn revert_now(original: &Config) {
    let Ok(connection) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else {
        return;
    };
    let call = |method: &str, args: Option<&glib::Variant>| {
        connection.call_sync(
            Some(MUTTER),
            MUTTER_PATH,
            MUTTER,
            method,
            args,
            None,
            gio::DBusCallFlags::NONE,
            3_000,
            gio::Cancellable::NONE,
        )
    };
    let serial = call("GetCurrentState", None)
        .ok()
        .and_then(|reply| parse_state(&reply))
        .map_or(original.serial, |c| c.serial);
    let _ = call(
        "ApplyMonitorsConfig",
        Some(&apply_arguments(original, serial, 1)),
    );
}

struct Drag {
    index: usize,
    start: (i32, i32),
    offset: (f32, f32),
}

pub struct Displays {
    state: Live<State>,
    night: Option<Gs>,
    mutter: Option<Gs>,
    /// What mutter has, and what is being edited.
    original: Option<Config>,
    edited: Option<Config>,
    /// The number of the reading the edits started from.
    read: u64,
    selected: usize,
    drag: Option<Drag>,
    /// The confirmation on screen: its number and when it appeared.
    asking: Option<(Trial, f64)>,
    /// Read again at this time: the desktop reloads its screens a moment after an option changes.
    again: Option<f64>,
}

impl Displays {
    pub fn new(bg: &Bg) -> Self {
        let state = Live::new(bg, State::default());
        state.run(|live| async move { load(&live).await });
        Self {
            state,
            night: gs::open(COLOR),
            mutter: gs::open(MUTTER_SETTINGS).filter(|g| g.has("experimental-features")),
            original: None,
            edited: None,
            read: 0,
            selected: 0,
            drag: None,
            asking: None,
            again: None,
        }
    }

    /// Edits the configuration with `f`, keeping the result only if it is still valid.
    fn edit(&mut self, f: impl FnOnce(&mut Config, usize)) {
        let Some(config) = &self.edited else {
            return;
        };
        let mut next = config.clone();
        let index = self.selected.min(next.logicals.len().saturating_sub(1));
        f(&mut next, index);
        if next != *config && next.is_valid() {
            self.edited = Some(next);
        }
    }

    fn take_readings(&mut self) {
        let (loaded, trial) = {
            let state = self.state.get();
            (state.loaded.clone(), state.trial.clone())
        };
        match loaded {
            Some((read, config)) if read != self.read => {
                self.read = read;
                self.original = Some(config.clone());
                self.edited = Some(config);
                self.drag = None;
            }
            Some(_) => {}
            None => {
                self.original = None;
                self.edited = None;
            }
        }
        match trial {
            Some(trial)
                if self
                    .asking
                    .as_ref()
                    .is_none_or(|(t, _)| t.turn != trial.turn) =>
            {
                self.asking = Some((trial, -1.0));
            }
            Some(_) => {}
            None => self.asking = None,
        }
    }

    /// The screens drawn where they are, to be dragged about.
    fn canvas(&mut self, ui: &mut Ui, look: &Look, config: &Config) {
        let width = ui.available_width();
        let (area, response) = ui.allocate_exact_size(vec2(width, 200.0), Sense::click_and_drag());
        response.widget_info(|| WidgetInfo::labeled(ui::Role::Image, true, tr("Arrangement")));
        let (k, ox, oy) = view(config, f64::from(area.width()), f64::from(area.height()));
        let place = |x: f64, y: f64, w: f64, h: f64| {
            Rect::from_min_size(
                area.min + vec2((ox + x * k) as f32, (oy + y * k) as f32),
                vec2((w * k) as f32, (h * k) as f32),
            )
        };
        let rect_of = |i: usize| {
            let l = &config.logicals[i];
            let (w, h) = config.size(i);
            place(f64::from(l.x), f64::from(l.y), f64::from(w), f64::from(h))
        };
        if response.drag_started() || response.clicked() {
            let at = response
                .interact_pointer_pos()
                .map(|p| p - response.drag_delta());
            let hit = at.and_then(|at| {
                (0..config.logicals.len())
                    .rev()
                    .find(|&i| rect_of(i).contains(at))
            });
            if let Some(index) = hit {
                self.selected = index;
                if response.drag_started() {
                    let l = &config.logicals[index];
                    self.drag = Some(Drag {
                        index,
                        start: (l.x, l.y),
                        offset: (0.0, 0.0),
                    });
                }
            }
        }
        if response.dragged() || response.drag_stopped() {
            if let Some(drag) = &mut self.drag {
                drag.offset.0 += response.drag_delta().x;
                drag.offset.1 += response.drag_delta().y;
            }
        }
        for (i, logical) in config.logicals.iter().enumerate() {
            let mut rect = rect_of(i);
            if let Some(drag) = self.drag.as_ref().filter(|d| d.index == i) {
                rect = rect.translate(vec2(drag.offset.0, drag.offset.1));
            }
            let selected = i == self.selected;
            let round = CornerRadius::same(8);
            let ink = look.ink();
            ui.painter().rect_filled(
                rect,
                round,
                ink.gamma_multiply(if selected { 0.16 } else { 0.07 }),
            );
            ui.painter().rect_stroke(
                rect,
                round,
                Stroke::new(
                    if selected { 2.5 } else { 1.2 },
                    ink.gamma_multiply(if selected { 0.95 } else { 0.35 }),
                ),
                ui::StrokeKind::Inside,
            );
            // The number, and a star beside it when this is the main screen.
            let size = (rect.height() * 0.38).clamp(12.0, 34.0);
            let primary = logical.primary;
            let shift = if primary { size * 0.55 } else { 0.0 };
            ui.painter().text(
                rect.center() - vec2(shift, 0.0),
                ui::Align2::CENTER_CENTER,
                (i + 1).to_string(),
                look.strong(size),
                ink,
            );
            if primary {
                kit::star_shape(
                    ui.painter(),
                    pos2(rect.center().x + shift, rect.center().y),
                    size * 0.45,
                    ink,
                    true,
                );
            }
        }
        if response.drag_stopped() {
            if let Some(drag) = self.drag.take() {
                let x = drag.start.0 + (f64::from(drag.offset.0) / k).round() as i32;
                let y = drag.start.1 + (f64::from(drag.offset.1) / k).round() as i32;
                self.selected = drag.index;
                self.edit(|c, _| c.move_to(drag.index, x, y));
            }
        }
    }

    fn screen(&mut self, rows: &mut kit::Rows<'_>, config: &Config) {
        let look = rows.look();
        let count = config.logicals.len();
        let index = self.selected.min(count.saturating_sub(1));
        self.selected = index;
        if count > 1 {
            let names: Vec<String> = (0..count)
                .map(|i| {
                    let name = config.logicals[i]
                        .monitors
                        .first()
                        .and_then(|(c, _)| config.monitor(c))
                        .map(|m| m.name.clone())
                        .unwrap_or_default();
                    format!("{} · {}", i + 1, name)
                })
                .collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            rows.row("monitor", tr("Screen"), "", |ui| {
                if let Some(at) =
                    kit::pick(ui, look, "screen", tr("Screen"), &names, Some(index), 260.0)
                {
                    self.selected = at;
                }
            });
        }
        if let Some(mode) = config.mode_of(index) {
            let size = (mode.width, mode.height);
            let sizes = config.resolutions(index);
            let labels: Vec<String> = sizes.iter().map(|(w, h)| format!("{w} × {h}")).collect();
            let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
            rows.row("fullscreen", tr("Resolution"), "", |ui| {
                let now = sizes.iter().position(|s| *s == size);
                if let Some(size) = kit::pick(
                    ui,
                    look,
                    "resolution",
                    tr("Resolution"),
                    &labels,
                    now,
                    200.0,
                )
                .and_then(|at| sizes.get(at).copied())
                {
                    self.edit(|c, i| {
                        c.set_resolution(i, size);
                    });
                }
            });
            let rates = config.refresh_rates(index, size);
            let labels: Vec<String> = rates.iter().map(|m| rate_text(m.refresh)).collect();
            let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
            rows.row("refresh", tr("Refresh rate"), "", |ui| {
                // With one rate there is nothing to choose.
                ui.add_enabled_ui(rates.len() > 1, |ui| {
                    let now = rates.iter().position(|m| m.id == mode.id);
                    let picked =
                        kit::pick(ui, look, "refresh", tr("Refresh rate"), &labels, now, 200.0);
                    if let Some(id) = picked.and_then(|at| rates.get(at)).map(|m| m.id.clone()) {
                        self.edit(|c, i| {
                            c.set_mode(i, &id);
                        });
                    }
                });
            });
        }
        let feature = self.mutter.as_ref().map(experimental_vrr);
        let available = config.vrr_available(index);
        let note = tr(if available {
            "The screen follows the frame rate of games and videos (FreeSync, G-Sync Compatible)"
        } else if feature == Some(false) {
            "Turn on \"Offer adaptive refresh rate\" below first"
        } else {
            "This screen does not offer it"
        });
        if let Some(on) = kit::switch_row(
            rows,
            "shuffle",
            tr("Adaptive refresh rate"),
            note,
            config.vrr_on(index),
            available,
        ) {
            self.edit(|c, i| {
                c.set_vrr(i, on);
            });
        }
        let Some(logical) = config.logicals.get(index) else {
            return;
        };
        let scales = config.scales(index);
        let labels: Vec<String> = scales
            .iter()
            .map(|s| format!("{} %", (s * 100.0).round() as i64))
            .collect();
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        rows.row("zoom", tr("Scale"), "", |ui| {
            ui.add_enabled_ui(scales.len() > 1, |ui| {
                let now = scales
                    .iter()
                    .position(|s| (s - logical.scale).abs() < 0.001);
                let picked = kit::pick(ui, look, "scale", tr("Scale"), &labels, now, 160.0);
                if let Some(scale) = picked.and_then(|at| scales.get(at).copied()) {
                    self.edit(|c, i| {
                        c.set_scale(i, scale);
                    });
                }
            });
        });
        let orientations: Vec<&str> = ORIENTATIONS.iter().map(|l| tr(l)).collect();
        rows.row("rotate", tr("Orientation"), "", |ui| {
            let now = Some(logical.transform as usize).filter(|t| *t < 4);
            if let Some(transform) = kit::pick(
                ui,
                look,
                "orientation",
                tr("Orientation"),
                &orientations,
                now,
                260.0,
            ) {
                self.edit(|c, i| {
                    c.set_transform(i, transform as u32);
                });
            }
        });
        if count > 1 {
            // The main screen cannot be switched off from here; make another the main one first.
            if let Some(true) = kit::switch_row(
                rows,
                "highlight",
                tr("Main screen"),
                tr("The top bar and new windows go here"),
                logical.primary,
                !logical.primary,
            ) {
                self.edit(|c, i| c.set_primary(i));
            }
            rows.row("power", tr("Use this screen"), "", |ui| {
                if kit::button(ui, look, tr("Turn off")).clicked() {
                    self.edit(|c, i| {
                        c.disable(i);
                    });
                }
            });
        }
        if let (Some(mutter), Some(on)) = (&self.mutter, feature) {
            if let Some(on) = kit::switch_row(
                rows,
                "bulb",
                tr("Offer adaptive refresh rate"),
                tr("Experimental in the desktop; the screens that support it then show the option above"),
                on,
                true,
            ) {
                set_experimental_vrr(mutter, on);
                self.again = Some(-1.0);
            }
        }
    }

    /// The "keep these settings?" sheet: it goes back when the time runs out or it is left.
    fn confirm(&mut self, ctx: &ui::Context, look: &Look) {
        let now = ctx.input(|i| i.time);
        let Some((trial, since)) = &mut self.asking else {
            return;
        };
        if *since < 0.0 {
            *since = now;
        }
        let left = (CONFIRM_SECONDS - (now - *since)).ceil().max(0.0);
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
        let mut answer = None;
        let id = Id::unique(("keep display settings", trial.turn));
        let closed = sheet(ctx, look, id, 420.0, |ui| {
            heading(ui, look, tr("Keep these display settings?"));
            kit::quiet(
                ui,
                look,
                &tr("The previous settings come back in %d seconds")
                    .replace("%d", &(left as u32).to_string()),
            );
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if kit::button(ui, look, tr("Revert settings")).clicked() {
                    answer = Some(false);
                }
                if kit::primary(ui, look, tr("Keep changes")).clicked() {
                    answer = Some(true);
                }
            });
        });
        if let Some(keep) = answer.or((closed || left <= 0.0).then_some(false)) {
            let trial = trial.clone();
            self.asking = None;
            finish(&self.state, trial, keep);
            ctx.request_repaint();
        }
    }
}

impl Page for Displays {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look = cx.look;
        let now = ui.input(|i| i.time);
        match &mut self.again {
            Some(at) if *at < 0.0 => {
                *at = now + 2.0;
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs(2));
            }
            Some(at) if now >= *at => {
                self.again = None;
                self.state.run(|live| async move { load(&live).await });
            }
            _ => {}
        }
        self.take_readings();
        let (failed, busy) = {
            let state = self.state.get();
            (state.failed, state.busy)
        };
        match self.edited.clone() {
            None => {
                kit::group(ui, look, tr("Screens"), "", |rows| {
                    let text = if failed {
                        tr("The screens could not be read")
                    } else {
                        tr("Looking for screens…")
                    };
                    rows.row("monitor", text, "", |_| {});
                });
            }
            Some(config) => {
                if config.logicals.len() > 1 {
                    kit::group(
                        ui,
                        look,
                        tr("Arrangement"),
                        tr("Drag the screens to where they are on your desk"),
                        |rows| self.canvas(rows.next(), look, &config),
                    );
                }
                kit::group(ui, look, tr("Screens"), "", |rows| {
                    self.screen(rows, &config)
                });
                let disabled = config.disabled();
                if !disabled.is_empty() {
                    let mut turn_on = None;
                    kit::group(ui, look, tr("Screens that are off"), "", |rows| {
                        for monitor in &disabled {
                            rows.row("monitor", &monitor.name, &monitor.connector, |ui| {
                                if kit::button(ui, look, tr("Turn on")).clicked() {
                                    turn_on = Some(monitor.connector.clone());
                                }
                            });
                        }
                    });
                    if let Some(connector) = turn_on {
                        self.edit(|c, _| {
                            c.enable(&connector);
                        });
                    }
                }
                let dirty = self.original != self.edited && !busy;
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), look.size(32.0)),
                    ui::Layout::right_to_left(ui::Align::Center),
                    |ui| {
                        ui.add_enabled_ui(dirty, |ui| {
                            if kit::primary(ui, look, tr("Apply")).clicked() {
                                if let (Some(edited), Some(original)) =
                                    (self.edited.clone(), self.original.clone())
                                {
                                    if edited.is_valid() {
                                        try_out(&self.state, edited, original);
                                    }
                                }
                            }
                            if kit::button(ui, look, tr("Revert")).clicked() {
                                self.edited.clone_from(&self.original);
                                self.selected = 0;
                            }
                        });
                    },
                );
            }
        }
        if let Some(g) = &self.night {
            gs::group(
                ui,
                look,
                tr("Night Light"),
                vec![
                    g.switch(
                        "night-light-enabled",
                        tr("Turn on"),
                        tr("Warmer colors in the evening"),
                    ),
                    g.switch(
                        "night-light-schedule-automatic",
                        tr("Sunset to sunrise"),
                        "",
                    ),
                    g.spin(
                        "night-light-schedule-from",
                        tr("From (hour)"),
                        (0.0, 23.5, 0.5),
                    ),
                    g.spin("night-light-schedule-to", tr("To (hour)"), (0.0, 23.5, 0.5)),
                    g.slider(
                        "night-light-temperature",
                        tr("Color temperature"),
                        tr("Warmer to the right"),
                        (1700.0, 4700.0, 100.0),
                    ),
                ],
            );
        }
        self.confirm(ui.ctx(), look);
    }

    fn leave(&mut self) {
        // Nobody is there to confirm any more.
        if let Some((trial, _)) = self.asking.take() {
            finish(&self.state, trial, false);
        }
    }

    fn closing(&mut self) {
        let trial = self.state.get().trial.take();
        if let Some(trial) = trial {
            revert_now(&trial.original);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(
        id: &str,
        w: i32,
        h: i32,
        r: f64,
        current: bool,
    ) -> (
        String,
        i32,
        i32,
        f64,
        f64,
        Vec<f64>,
        HashMap<String, glib::Variant>,
    ) {
        let mut props = HashMap::new();
        if current {
            props.insert("is-current".to_owned(), true.to_variant());
        }
        (id.to_owned(), w, h, r, 1.0, vec![1.0, 2.0], props)
    }

    fn state() -> glib::Variant {
        let ids = |c: &str| {
            (
                c.to_owned(),
                "DEL".to_owned(),
                "U2720Q".to_owned(),
                "1".to_owned(),
            )
        };
        let mut monitor_props = HashMap::new();
        monitor_props.insert("display-name".to_owned(), "Dell U2720Q".to_variant());
        let monitors = vec![(
            ids("DP-1"),
            vec![
                mode("m4k", 3840, 2160, 60.0, false),
                mode("mhd", 1920, 1080, 59.94, true),
            ],
            monitor_props,
        )];
        let logical = vec![(
            0i32,
            0i32,
            1.25f64,
            0u32,
            true,
            vec![ids("DP-1")],
            HashMap::<String, glib::Variant>::new(),
        )];
        (
            7u32,
            monitors,
            logical,
            HashMap::<String, glib::Variant>::new(),
        )
            .to_variant()
    }

    #[test]
    fn the_screen_in_use_and_its_mode_are_read() {
        let config = parse_state(&state()).expect("a configuration");
        assert_eq!(config.serial, 7);
        assert_eq!(config.monitors[0].name, "Dell U2720Q");
        assert_eq!(
            config.logicals[0].monitors,
            vec![("DP-1".to_owned(), "mhd".to_owned())]
        );
        assert_eq!(config.logicals[0].scale, 1.25);
        assert!(config.logicals[0].primary);
    }

    #[test]
    fn a_reply_of_another_shape_gives_nothing() {
        assert!(parse_state(&"nothing".to_variant()).is_none());
    }

    #[test]
    fn what_is_sent_has_the_shape_mutter_expects() {
        let config = parse_state(&state()).expect("a configuration");
        let args = apply_arguments(&config, 9, 1);
        assert_eq!(args.type_().as_str(), "(uua(iiduba(ssa{sv}))a{sv})");
        assert_eq!(args.child_value(0).get::<u32>(), Some(9));
    }

    #[test]
    fn a_rate_shows_decimals_only_when_it_has_them() {
        assert_eq!(rate_text(60.0), "60 Hz");
        assert_eq!(rate_text(59.94), "59.94 Hz");
        assert_eq!(rate_text(119.9999), "120 Hz");
    }
}
