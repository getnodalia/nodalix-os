// SPDX-License-Identifier: GPL-3.0-or-later
//! The clock's menu: the past notifications and the month. It opens over the windows from the
//! date of the bar and leaves once it is done with.

mod agenda;
mod inbox;
mod view;

use chrono::Local;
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

enum Update {
    History(inbox::Inbox),
    Agenda(agenda::Reply),
}

struct Clock {
    past: inbox::Inbox,
    view: View,
    doer: inbox::Worker,
    read: Option<Channel<Update>>,
    tell: Sender<Update>,
    reader: agenda::Reader,
}

impl App for Clock {
    const LASTS: bool = true;

    fn ui(&mut self, ui: &mut egui::Ui, palette: &Palette, _: Option<&wl_seat::WlSeat>) -> bool {
        let now = Local::now().naive_local();
        let outcome = self.view.show(ui, palette, now, &self.past.items);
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
            Outcome::Remove(_) | Outcome::Clear | Outcome::Activate(_) => {}
        }
        let Some(command) = self.past.command(outcome) else {
            return true;
        };
        if self.doer.send(command).is_err() {
            tracing::warn!("nothing is doing what is asked");
            return true;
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
                    Update::History(past) => {
                        if app.past.source != past.source {
                            app.view.reset_inbox();
                        }
                        app.past = past;
                    }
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
    let (doer, working) = inbox::start(move |inbox| {
        let _ = told.send(Update::History(inbox));
    });
    let app = Clock {
        past: inbox::Inbox::default(),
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
