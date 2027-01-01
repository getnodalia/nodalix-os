// SPDX-License-Identifier: GPL-3.0-or-later
//! The media keys' program. The engine starts it for each press: the first one stays a moment
//! to show how loud or bright it now is, and the ones after it hand their word to it.

mod model;
mod view;

use std::{
    path::Path,
    process::Command,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use nodalia_theme::Palette;
use nodalix_shell::{
    devices,
    host::{self, App, Shape, Surface},
    toolkit::{
        reexports::{
            calloop::{
                LoopHandle,
                channel::{Channel, Event, channel},
            },
            client::protocol::wl_seat,
        },
        shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer},
    },
};
use zbus::{blocking::Connection, interface};

use crate::view::{Shown, Sign};

type Host = host::Host<Osd>;

const NAME: &str = "os.nodalix.Osd";
const PATH: &str = "/os/nodalix/Osd";
/// How long the pill stays after the last press.
const STAYS: Duration = Duration::from_millis(1500);
/// How far from the foot of the screen, which leaves the dock clear.
const ABOVE: i32 = 110;

struct Keys(mpsc::Sender<String>);

#[interface(name = "os.nodalix.Osd")]
impl Keys {
    fn press(&self, word: String) {
        if self.0.send(word).is_err() {
            tracing::warn!("nothing is left to answer the key");
        }
    }
}

struct Osd {
    shown: Shown,
    meter: nodalix_shell::level::Meter,
    last: Instant,
    opened: Option<Instant>,
    read: Option<Channel<Option<Shown>>>,
}

fn wpctl(arguments: &[&str]) -> Option<String> {
    let output = Command::new("wpctl").args(arguments).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    output.status.success().then_some(text)
}

/// Turns the sound as the word says and reads how it is left.
fn sound(word: &str) -> Option<Shown> {
    for run in model::sound(word) {
        wpctl(&run)?;
    }
    let microphone = word == "mic-mute";
    let device = if microphone {
        model::SOURCE
    } else {
        model::SINK
    };
    let (level, muted) = devices::volume(&wpctl(&["get-volume", device])?)?;
    let sign = if microphone {
        Sign::Microphone { muted }
    } else {
        Sign::Sound { muted }
    };
    Some(Shown { sign, level })
}

fn light(up: bool) -> Option<Shown> {
    let (device, now, most) = devices::backlight(Path::new("/sys/class/backlight"))?;
    let next = model::light_step(now, most, up);
    if let Err(error) = devices::set_light(&device, next) {
        tracing::warn!(%error, "could not change the light");
        return None;
    }
    Some(Shown {
        sign: Sign::Light,
        level: next as f32 / most as f32,
    })
}

fn turn(word: &str) -> Option<Shown> {
    match word {
        "light-up" => light(true),
        "light-down" => light(false),
        "keyboard-up" | "keyboard-down" | "keyboard-toggle" => {
            let (device, now, most) = devices::keyboard_backlight(Path::new(devices::LEDS))?;
            let next = model::keyboard_step(word, now, most)?;
            if next != now
                && let Err(error) = devices::set_keyboard_light(&device, next)
            {
                tracing::warn!(%error, "could not change the keyboard light");
                return None;
            }
            Some(Shown {
                sign: Sign::Keyboard,
                level: next as f32 / most as f32,
            })
        }
        _ => sound(word),
    }
}

/// Asks a media player on the bus, over MPRIS.
fn play(session: &Connection, method: &str) -> zbus::Result<()> {
    let names: Vec<String> = session
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus"),
            "ListNames",
            &(),
        )?
        .body()
        .deserialize()?;
    let players: Vec<(String, String)> = names
        .into_iter()
        .filter(|name| name.starts_with("org.mpris.MediaPlayer2."))
        .map(|name| {
            let status = session
                .call_method(
                    Some(name.as_str()),
                    "/org/mpris/MediaPlayer2",
                    Some("org.freedesktop.DBus.Properties"),
                    "Get",
                    &("org.mpris.MediaPlayer2.Player", "PlaybackStatus"),
                )
                .ok()
                .and_then(|answer| {
                    let value: zbus::zvariant::OwnedValue = answer.body().deserialize().ok()?;
                    String::try_from(value).ok()
                })
                .unwrap_or_default();
            (name, status)
        })
        .collect();
    if let Some(name) = model::player(&players) {
        session.call_method(
            Some(name),
            "/org/mpris/MediaPlayer2",
            Some("org.mpris.MediaPlayer2.Player"),
            method,
            &(),
        )?;
    }
    Ok(())
}

/// Hands a word to the one already showing, if there is one.
fn hand_over(session: &Connection, word: &str) -> bool {
    session
        .call_method(Some(NAME), PATH, Some(NAME), "Press", &word)
        .is_ok()
}

/// One entrance per burst. Sleep through the hold instead of painting a
/// static pill at the display refresh rate for the entire 1.5 seconds.
fn visibility(age: Duration, remaining: Duration, animate: bool) -> (f32, Option<Duration>) {
    const IN: Duration = Duration::from_millis(120);
    const OUT: Duration = Duration::from_millis(150);
    if !animate || remaining.is_zero() {
        return (1., None);
    }
    let ease = |part: Duration, span: Duration| {
        let t = (part.as_secs_f32() / span.as_secs_f32()).clamp(0., 1.);
        t * t * (3. - 2. * t)
    };
    if remaining <= OUT {
        (ease(remaining, OUT), Some(Duration::ZERO))
    } else if age < IN {
        (0.56 + 0.44 * ease(age, IN), Some(Duration::ZERO))
    } else {
        (1., Some(remaining - OUT))
    }
}

impl App for Osd {
    const LASTS: bool = true;

    fn ui(&mut self, ui: &mut egui::Ui, palette: &Palette, _: Option<&wl_seat::WlSeat>) -> bool {
        let now = Instant::now();
        let age = now.duration_since(*self.opened.get_or_insert(now));
        let remaining = STAYS.saturating_sub(now.duration_since(self.last));
        if remaining.is_zero() {
            return false;
        }
        let (alpha, repaint) =
            visibility(age, remaining, ui.ctx().global_style().animation_time > 0.);
        if let Some(wait) = repaint {
            ui.ctx().request_repaint_after(wait);
        }
        ui.set_opacity(alpha);
        view::draw(ui, palette, self.shown, &mut self.meter);
        true
    }

    fn next_change(&self) -> Option<Duration> {
        Some(STAYS.saturating_sub(self.last.elapsed()))
    }

    // Presses go through it to whatever is under.
    fn shape(&self) -> Option<Shape> {
        Some(Shape {
            size: (view::WIDTH, view::HEIGHT),
            body: [0, 0, 0, 0],
            extra: None,
        })
    }

    fn watch(&mut self, handle: &LoopHandle<'static, Host>) {
        let Some(read) = self.read.take() else {
            return;
        };
        let added = handle.insert_source(read, |event, (), host: &mut Host| {
            if let Event::Msg(shown) = event {
                // Nothing to show: this machine has no such thing.
                if let Some(shown) = shown {
                    host.app.shown = shown;
                    host.app.last = Instant::now();
                }
                host.redraw();
            }
        });
        if let Err(error) = added {
            tracing::warn!(%error, "the change is not shown");
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let filter =
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let Some(word) = std::env::args().nth(1) else {
        return Err("give the key's word, such as volume-up".into());
    };
    let session = Connection::session()?;
    if let Some(method) = model::playback(&word) {
        play(&session, method)?;
        return Ok(());
    }
    if hand_over(&session, &word) {
        return Ok(());
    }

    let (keys, pressed) = mpsc::channel::<String>();
    let service = zbus::blocking::connection::Builder::session()?
        .serve_at(PATH, Keys(keys.clone()))?
        .name(NAME)?
        .build();
    // Two presses at once: the other one got there first.
    let _service = match service {
        Ok(service) => service,
        Err(error) if hand_over(&session, &word) => {
            tracing::debug!(%error, "handed over");
            return Ok(());
        }
        Err(error) => return Err(error.into()),
    };
    // Without it there is nothing to show, and the key is still done.
    let Some(first) = turn(&word) else {
        return Ok(());
    };
    let (told, read) = channel();
    thread::spawn(move || {
        for word in pressed {
            // Nobody is left to tell once the pill has gone.
            let _ = told.send(turn(&word));
        }
    });
    let app = Osd {
        shown: first,
        meter: Default::default(),
        last: Instant::now(),
        opened: None,
        read: Some(read),
    };
    let surface = Surface {
        namespace: "osd",
        layer: Layer::Overlay,
        anchor: Anchor::BOTTOM,
        width: view::WIDTH,
        height: view::HEIGHT,
        margin_bottom: ABOVE,
        exclusive_zone: -1,
        keyboard: KeyboardInteractivity::None,
    };
    host::run(surface, |_, _| app)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn osd_sleeps_during_hold_and_never_replays_entry_on_each_key() {
        let ms = Duration::from_millis;
        assert_eq!(visibility(ms(0), STAYS, false), (1., None));
        assert_eq!(visibility(ms(1440), ms(60), false), (1., None));
        let (first, next) = visibility(ms(0), STAYS, true);
        assert!(first > 0. && first < 1.);
        assert_eq!(next, Some(ms(0)));
        assert_eq!(visibility(ms(200), ms(1300), true), (1., Some(ms(1150))));
        assert_eq!(visibility(ms(500), STAYS, true), (1., Some(ms(1350))));
        let (fade, wait) = visibility(ms(1425), ms(75), true);
        assert_eq!(wait, Some(ms(0)));
        assert!((fade - 0.5).abs() < 0.001);
    }
}
