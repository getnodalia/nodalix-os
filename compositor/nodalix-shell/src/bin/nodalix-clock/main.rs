// SPDX-License-Identifier: GPL-3.0-or-later
//! The clock's menu: the past notifications and the month. It opens over the windows from the
//! date of the bar and leaves once it is done with.

mod agenda;
mod view;

use std::{sync::mpsc, thread};

use chrono::{DateTime, Local};
use nodalia_theme::Palette;
use nodalix_shell::{
    host::{self, App, Surface},
    toolkit::{
        reexports::{
            calloop::{
                LoopHandle,
                channel::{Channel, Event, Sender, channel},
            },
            client::protocol::wl_seat,
        },
        shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer},
    },
};

use crate::view::{Outcome, Past, View};

type Host = host::Host<Clock>;

/// A past notification as the notifications' program tells it.
type Told = (u32, String, String, String, i64);

enum Update {
    History(Vec<Past>),
    Agenda(agenda::Reply),
}

struct Clock {
    past: Vec<Past>,
    view: View,
    doer: mpsc::Sender<Outcome>,
    read: Option<Channel<Update>>,
    tell: Sender<Update>,
    reader: agenda::Reader,
}

fn past((id, app, summary, body, at): Told) -> Past {
    let at = DateTime::from_timestamp(at, 0).unwrap_or_default();
    Past {
        id,
        app,
        summary,
        body,
        at: at.with_timezone(&Local).naive_local(),
    }
}

/// Asks the notifications' program.
fn ask<B: serde::Serialize + zbus::zvariant::DynamicType>(
    method: &str,
    body: &B,
) -> zbus::Result<zbus::Message> {
    zbus::blocking::Connection::session()?.call_method(
        Some("org.freedesktop.Notifications"),
        "/os/nodalix/Notifications",
        Some("os.nodalix.Notifications"),
        method,
        body,
    )
}

fn read() -> zbus::Result<Vec<Past>> {
    let told: Vec<Told> = ask("History", &())?.body().deserialize()?;
    Ok(told.into_iter().map(past).collect())
}

fn carry_out(outcome: Outcome) {
    let done = match outcome {
        Outcome::Remove(id) => ask("Remove", &id),
        Outcome::Activate(id) => ask("Activate", &id),
        Outcome::Clear => ask("Clear", &()),
        Outcome::Stay
        | Outcome::Close
        | Outcome::Calendar(_)
        | Outcome::Draft(_)
        | Outcome::Refresh => return,
    };
    if let Err(error) = done {
        tracing::warn!(%error, "the notifications were not told");
    }
}

impl App for Clock {
    const LASTS: bool = true;

    fn ui(&mut self, ui: &mut egui::Ui, palette: &Palette, _: Option<&wl_seat::WlSeat>) -> bool {
        let now = Local::now().naive_local();
        let outcome = self.view.show(ui, palette, now, &self.past);
        match outcome {
            Outcome::Calendar(day) | Outcome::Draft(day) => {
                let mut calendar = std::process::Command::new("/usr/bin/nodalix-calendar");
                // Earlier versions interpret all arguments as files to import.
                if std::path::Path::new(agenda::HELPER).is_file() {
                    let flag = if matches!(outcome, Outcome::Draft(_)) {
                        "--new-event"
                    } else {
                        "--day"
                    };
                    calendar.arg(flag).arg(day.format("%Y%m%d").to_string());
                }
                match calendar.spawn() {
                    Ok(_) => return false,
                    Err(_) => {
                        self.view.open_failed = true;
                        ui.ctx().request_repaint();
                        return true;
                    }
                }
            }
            Outcome::Stay | Outcome::Refresh => {
                if outcome == Outcome::Refresh {
                    self.reader.refresh();
                }
                let tell = self.tell.clone();
                let first = self.view.first(now.date());
                self.reader
                    .update(ui.ctx(), first, &mut self.view.agenda, move |reply| {
                        let _ = tell.send(Update::Agenda(reply));
                    });
                return true;
            }
            Outcome::Close => return false,
            Outcome::Remove(id) => self.past.retain(|notice| notice.id != id),
            Outcome::Clear => self.past.clear(),
            Outcome::Activate(_) => {}
        }
        if self.doer.send(outcome).is_err() {
            tracing::warn!("nothing is doing what is asked");
        }
        ui.ctx().request_repaint();
        !matches!(outcome, Outcome::Activate(_))
    }

    fn shape(&self) -> Option<host::Shape> {
        self.view
            .card
            .map(|(body, whole)| host::Shape::card(body, whole))
    }

    fn watch(&mut self, handle: &LoopHandle<'static, Host>) {
        let Some(read) = self.read.take() else {
            return;
        };
        let added = handle.insert_source(read, |event, (), host: &mut Host| {
            if let Event::Msg(update) = event {
                let app = &mut host.app;
                match update {
                    Update::History(past) => app.past = past,
                    Update::Agenda(reply) => app.reader.receive(reply, &mut app.view.agenda),
                }
                host.redraw();
            }
        });
        if let Err(error) = added {
            tracing::warn!(%error, "the past notifications are not shown");
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let filter =
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let (tell, past) = channel();
    let told = tell.clone();
    thread::spawn(move || match read() {
        // Nobody is left to tell if the menu has already closed.
        Ok(past) => drop(told.send(Update::History(past))),
        Err(error) => tracing::warn!(%error, "no past notifications"),
    });
    let (doer, asked) = mpsc::channel::<Outcome>();
    let working = thread::spawn(move || asked.into_iter().for_each(carry_out));
    let app = Clock {
        past: Vec::new(),
        view: View::default(),
        doer,
        read: Some(past),
        tell,
        reader: agenda::Reader::default(),
    };
    let surface = Surface {
        namespace: "clock",
        layer: Layer::Overlay,
        anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
        width: 0,
        height: 0,
        margin_bottom: 0,
        // Below the bar, not under it.
        exclusive_zone: 0,
        keyboard: KeyboardInteractivity::Exclusive,
    };
    host::run(surface, |_, _| app)?;
    // The sender went with the menu; what was still waiting is done before leaving.
    if working.join().is_err() {
        tracing::warn!("something asked was not done");
    }
    Ok(())
}
