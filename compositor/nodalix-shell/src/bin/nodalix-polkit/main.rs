// SPDX-License-Identifier: GPL-3.0-or-later
//! Asks for a password when a program needs permission. Run with no arguments it waits for
//! polkit; `--ask` is the window it opens for each request.

mod agent;
mod conversation;
mod helper;
mod view;

use std::{cell::Cell, io::Read, rc::Rc};

use nodalia_theme::Palette;
use nodalix_shell::{
    host::{self, App, Surface},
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

use crate::{
    conversation::Conversation,
    helper::Said,
    view::{Outcome, View},
};

type Host = host::Host<Window>;

/// How many wrong passwords end the request.
const TRIES: u32 = 3;

struct Window {
    view: View,
    conversation: Conversation,
    heard: Option<Channel<Option<Said>>>,
    /// Set when the permission is given, which outlives the window.
    granted: Rc<Cell<bool>>,
    over: bool,
}

impl Window {
    fn obey(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Stay => {}
            Outcome::Cancel => self.over = true,
            Outcome::Answer(password) => self.conversation.answer(password),
        }
    }
}

impl App for Window {
    fn shape(&self) -> Option<host::Shape> {
        self.view
            .card
            .map(|(body, whole)| host::Shape::card(body, whole))
    }
    fn typed(&mut self, key: Option<egui::Key>, text: &str) -> bool {
        let outcome = self.view.key(key, text);
        self.obey(outcome);
        true
    }

    fn ui(&mut self, ui: &mut egui::Ui, palette: &Palette, _: Option<&wl_seat::WlSeat>) -> bool {
        let outcome = self.view.show(ui, palette);
        self.obey(outcome);
        !self.over
    }

    fn watch(&mut self, handle: &LoopHandle<'static, Host>) {
        let Some(heard) = self.heard.take() else {
            return;
        };
        let added = handle.insert_source(heard, |event, (), host: &mut Host| {
            if let Event::Msg(said) = event {
                match said {
                    Some(Said::Verdict(true)) => {
                        host.app.granted.set(true);
                        host.app.over = true;
                    }
                    Some(said) => host.app.view.hear(said),
                    // The helper could not be talked to: there is no way to say yes.
                    None => host.app.over = true,
                }
                host.redraw();
            }
        });
        if let Err(error) = added {
            tracing::warn!(%error, "the helper cannot be heard");
            self.over = true;
        }
    }
}

/// Shows the window for one request. `true` if the permission was given.
fn ask() -> Result<bool, Box<dyn std::error::Error>> {
    let mut told = String::new();
    std::io::stdin().read_to_string(&mut told)?;
    let (message, user, cookie) = agent::requested(&told).ok_or("no request was given")?;
    let (said, heard) = channel();
    let conversation = Conversation::start(user.clone(), cookie, TRIES, move |line| {
        // Nobody is left to tell once the window has gone.
        let _ = said.send(line);
    });
    let granted = Rc::new(Cell::new(false));
    let window = Window {
        view: View::new(message, user),
        conversation,
        heard: Some(heard),
        granted: Rc::clone(&granted),
        over: false,
    };
    let surface = Surface {
        namespace: "polkit",
        layer: Layer::Overlay,
        anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
        width: 0,
        height: 0,
        margin_bottom: 0,
        // Over the bar too: nothing else is to be pressed.
        exclusive_zone: -1,
        keyboard: KeyboardInteractivity::Exclusive,
    };
    host::run(surface, |_, _| window)?;
    Ok(granted.get())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let filter =
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into());
    tracing_subscriber::fmt().with_env_filter(filter).init();

    if std::env::args().nth(1).as_deref() == Some("--ask") {
        std::process::exit(i32::from(!ask()?));
    }
    agent::serve()?;
    Ok(())
}
