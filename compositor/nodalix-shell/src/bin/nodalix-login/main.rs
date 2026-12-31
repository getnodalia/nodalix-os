// SPDX-License-Identifier: GPL-3.0-or-later
//! Access to a new session. Never installed as part of the current desktop.
mod broker;
mod view;

use broker::{Action, Broker, Desktop, Reply};
use egui::Key;
use nodalia_theme::Palette;
use nodalix_shell::{
    host::{self, App, Surface},
    secret::Entry,
    toolkit::{
        reexports::{
            calloop::{
                LoopHandle,
                channel::{self, Channel, Event},
            },
            client::protocol::wl_seat,
        },
        shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer},
    },
};
use std::{
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

const INACTIVE: Duration = Duration::from_secs(60);

enum Page {
    Account,
    Waiting,
    Challenge { prompt: String, hidden: bool },
    Preview,
    Failed,
    Finished,
}

struct Login {
    desktop: Desktop,
    page: Page,
    username: String,
    visible: String,
    secret: Entry,
    refused: bool,
    last: Instant,
    worker: Option<mpsc::Sender<Action>>,
    messages: Option<Channel<Reply>>,
}

impl Login {
    fn new(worker: Option<mpsc::Sender<Action>>, messages: Option<Channel<Reply>>) -> Self {
        Self {
            desktop: Desktop::Native,
            page: Page::Account,
            username: if worker.is_some() {
                String::new()
            } else {
                "Demo".into()
            },
            visible: String::new(),
            secret: Entry::default(),
            refused: false,
            last: Instant::now(),
            worker,
            messages,
        }
    }
    fn clear_answer(&mut self) {
        self.secret = Entry::default();
        self.visible.clear();
    }
    fn send(&mut self, action: Action) {
        self.clear_answer();
        self.page = if self
            .worker
            .as_ref()
            .is_some_and(|worker| worker.send(action).is_ok())
        {
            Page::Waiting
        } else {
            Page::Failed
        };
    }
    fn receive(&mut self, reply: Reply) {
        self.clear_answer();
        self.last = Instant::now();
        self.page = match reply {
            Reply::Reset(failed) => {
                self.refused = failed;
                self.username.clear();
                Page::Account
            }
            Reply::Prompt { text, hidden } => Page::Challenge {
                prompt: text,
                hidden,
            },
            Reply::Started => Page::Finished,
            Reply::Unavailable => Page::Failed,
        };
    }
    fn submit(&mut self) {
        match self.page {
            Page::Account if self.worker.is_none() => self.page = Page::Preview,
            Page::Preview => self.page = Page::Account,
            Page::Account if broker::account(&self.username) => {
                self.refused = false;
                self.send(Action::Begin(self.username.clone(), self.desktop));
            }
            Page::Challenge { hidden, .. } => {
                let response = if hidden {
                    self.secret.submit().unwrap_or_default()
                } else {
                    Zeroizing::new(std::mem::take(&mut self.visible))
                };
                self.send(Action::Answer(response));
            }
            _ => {}
        }
    }
    fn cancel(&mut self) {
        match self.page {
            Page::Challenge { .. } => self.send(Action::Cancel),
            Page::Preview => self.page = Page::Account,
            Page::Account if self.worker.is_none() => self.page = Page::Finished,
            Page::Account => {
                self.username.clear();
                self.refused = false;
            }
            _ => {}
        }
    }
    fn expire(&mut self) {
        if self.last.elapsed() >= INACTIVE
            && self.worker.is_some()
            && matches!(self.page, Page::Challenge { .. } | Page::Account)
        {
            self.cancel();
            self.last = Instant::now();
        }
    }
}

impl App for Login {
    fn typed(&mut self, key: Option<Key>, text: &str) -> bool {
        self.expire();
        self.last = Instant::now();
        match key {
            Some(Key::Escape) => self.cancel(),
            Some(Key::Enter) => self.submit(),
            Some(Key::Tab | Key::ArrowLeft | Key::ArrowRight)
                if matches!(self.page, Page::Account) =>
            {
                self.desktop = self.desktop.other();
            }
            _ if self.worker.is_some() => {
                let erase = key == Some(Key::Backspace);
                let printable = !text.chars().any(char::is_control);
                match self.page {
                    Page::Account => {
                        if erase {
                            self.username.pop();
                        } else if self.username.len() + text.len() <= 64 && printable {
                            self.username.push_str(text);
                        }
                        self.refused = false;
                    }
                    Page::Challenge { hidden: true, .. } => {
                        if erase {
                            self.secret.erase();
                        } else if printable {
                            self.secret.write(text);
                        }
                    }
                    Page::Challenge { hidden: false, .. } => {
                        if erase {
                            self.visible.pop();
                        } else if self.visible.len() + text.len() <= 512 && printable {
                            self.visible.push_str(text);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        true
    }
    fn next_change(&self) -> Option<Duration> {
        (self.worker.is_some() && matches!(self.page, Page::Account | Page::Challenge { .. }))
            .then(|| INACTIVE.saturating_sub(self.last.elapsed()))
    }
    fn ui(&mut self, ui: &mut egui::Ui, palette: &Palette, _: Option<&wl_seat::WlSeat>) -> bool {
        self.expire();
        view::paint(self, ui, palette);
        !matches!(self.page, Page::Finished)
    }
    fn watch(&mut self, handle: &LoopHandle<'static, host::Host<Self>>) {
        let Some(messages) = self.messages.take() else {
            return;
        };
        if handle
            .insert_source(messages, |event, (), host| {
                match event {
                    Event::Msg(reply) => host.app.receive(reply),
                    Event::Closed if !matches!(host.app.page, Page::Finished) => {
                        host.app.receive(Reply::Unavailable)
                    }
                    _ => {}
                }
                host.redraw();
            })
            .is_err()
        {
            self.receive(Reply::Unavailable);
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let login = match (args.next().as_deref(), args.next()) {
        (Some("--preview"), None) => Login::new(None, None),
        (Some("--greetd"), None) => {
            let mut broker = Broker::new(broker::connect()?);
            let (tx, rx) = mpsc::channel();
            let (reply, messages) = channel::channel();
            thread::spawn(move || {
                for action in rx {
                    let result = broker.handle(action).unwrap_or(Reply::Unavailable);
                    let end = matches!(result, Reply::Started | Reply::Unavailable);
                    if reply.send(result).is_err() || end {
                        break;
                    }
                }
            });
            Login::new(Some(tx), Some(messages))
        }
        _ => {
            return Err(
                "Use nodalix-login --preview or --greetd on an isolated greeter seat".into(),
            );
        }
    };
    let surface = Surface {
        namespace: "nodalix-login",
        layer: Layer::Overlay,
        anchor: Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT,
        width: 0,
        height: 0,
        margin_bottom: 0,
        exclusive_zone: -1,
        keyboard: KeyboardInteractivity::Exclusive,
    };
    host::run_everywhere(surface, |_, _| login)
}

#[cfg(test)]
mod tests;
