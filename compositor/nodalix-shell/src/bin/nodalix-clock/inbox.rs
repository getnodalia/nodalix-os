// SPDX-License-Identifier: GPL-3.0-or-later
//! Subscribe before the first read. Keep at most one more read pending while
//! the clock is open and never send a gesture to a replacement bus owner.
use std::{
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
};

use chrono::{DateTime, Local};
use zbus::{
    MatchRule,
    blocking::{Connection, MessageIterator},
    message::Type,
};

use crate::{Outcome, Past};

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/os/nodalix/Notifications";
const INTERFACE: &str = "os.nodalix.Notifications";
type Legacy = (u32, String, String, String, i64);
type Entry = (u32, String, String, String, i64, bool);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Source {
    owner: String,
    legacy: bool,
}

#[derive(Default)]
pub struct Inbox {
    pub source: Source,
    pub items: Vec<Past>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Read,
    Open(Source, u32),
    Dismiss(Source, Vec<u32>),
}

impl Inbox {
    pub fn command(&self, action: Outcome) -> Option<Command> {
        let current = |id| self.items.iter().find(|item| item.id == id);
        match action {
            Outcome::Activate(id) if current(id)?.opens => {
                Some(Command::Open(self.source.clone(), id))
            }
            Outcome::Remove(id) if current(id).is_some() => {
                Some(Command::Dismiss(self.source.clone(), vec![id]))
            }
            Outcome::Clear if !self.items.is_empty() => Some(Command::Dismiss(
                self.source.clone(),
                self.items.iter().map(|item| item.id).collect(),
            )),
            _ => None,
        }
    }
}

fn past((id, app, summary, body, at, opens): Entry) -> Past {
    let at = DateTime::from_timestamp(at, 0).unwrap_or_default();
    Past {
        id,
        app,
        summary,
        body,
        opens,
        at: at.with_timezone(&Local).naive_local(),
    }
}

fn read(bus: &Connection) -> zbus::Result<Inbox> {
    let ask = |method: &str| bus.call_method(Some(SERVICE), PATH, Some(INTERFACE), method, &());
    let (reply, legacy) = match ask("Inbox") {
        Ok(reply) => (reply, false),
        Err(zbus::Error::MethodError(name, ..))
            if name.as_str() == "org.freedesktop.DBus.Error.UnknownMethod" =>
        {
            (ask("History")?, true)
        }
        Err(error) => return Err(error),
    };
    let owner = reply
        .header()
        .sender()
        .ok_or(zbus::Error::MissingField)?
        .to_string();
    let items = if legacy {
        let rows: Vec<Legacy> = reply.body().deserialize()?;
        rows.into_iter()
            .map(|(id, app, title, body, at)| past((id, app, title, body, at, true)))
            .collect()
    } else {
        let rows: Vec<Entry> = reply.body().deserialize()?;
        rows.into_iter().map(past).collect()
    };
    Ok(Inbox {
        source: Source { owner, legacy },
        items,
    })
}

fn apply(bus: &Connection, action: Command) -> zbus::Result<()> {
    match action {
        Command::Read => {}
        Command::Open(source, id) => {
            let method = if source.legacy { "Activate" } else { "Open" };
            bus.call_method(
                Some(source.owner.as_str()),
                PATH,
                Some(INTERFACE),
                method,
                &id,
            )?;
        }
        Command::Dismiss(source, ids) => {
            let owner = Some(source.owner.as_str());
            if source.legacy {
                // Never clear unseen arrivals on an older service.
                for id in ids {
                    bus.call_method(owner, PATH, Some(INTERFACE), "Remove", &id)?;
                }
            } else {
                bus.call_method(owner, PATH, Some(INTERFACE), "Dismiss", &ids)?;
            }
        }
    }
    Ok(())
}

pub type Worker = Arc<mpsc::Sender<Command>>;

fn request(queue: &Weak<mpsc::Sender<Command>>, pending: &AtomicBool) -> bool {
    let Some(queue) = queue.upgrade() else {
        return false;
    };
    pending.swap(true, Ordering::AcqRel) || queue.send(Command::Read).is_ok()
}

fn follow(
    bus: &Connection,
    queue: Weak<mpsc::Sender<Command>>,
    pending: Arc<AtomicBool>,
) -> zbus::Result<()> {
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(SERVICE)?
        .path(PATH)?
        .interface(INTERFACE)?
        .member("Changed")?
        .build();
    let events = MessageIterator::for_match_rule(rule, bus, None)?;
    thread::spawn(move || {
        for event in events {
            if event.is_err() || !request(&queue, &pending) {
                break;
            }
        }
    });
    Ok(())
}

pub fn start(tell: impl Fn(Inbox) + Send + 'static) -> (Worker, thread::JoinHandle<()>) {
    let (send, receive) = mpsc::channel();
    let send = Arc::new(send);
    let queue = Arc::downgrade(&send);
    let thread = thread::spawn(move || {
        let Ok(bus) = Connection::session() else {
            tracing::warn!("the session bus is unavailable");
            return;
        };
        let pending = Arc::new(AtomicBool::new(false));
        if let Err(error) = follow(&bus, queue.clone(), pending.clone()) {
            tracing::warn!(%error, "the inbox is not live");
        }
        request(&queue, &pending);
        for action in receive {
            if action == Command::Read {
                pending.store(false, Ordering::Release);
                match read(&bus) {
                    Ok(inbox) => tell(inbox),
                    Err(error) => tracing::warn!(%error, "no past notifications"),
                }
            } else if let Err(error) = apply(&bus, action) {
                tracing::warn!(%error, "the notifications were not told");
                request(&queue, &pending);
            }
        }
    });
    (send, thread)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_and_open_use_only_the_keys_and_owner_of_the_displayed_snapshot() {
        let source = Source {
            owner: ":1.31".into(),
            legacy: false,
        };
        let item = |id, opens| past((id, "Correo".into(), "Cita".into(), String::new(), 48, opens));
        let mut inbox = Inbox {
            source: source.clone(),
            items: vec![item(15, true), item(13, false)],
        };
        assert_eq!(
            inbox.command(Outcome::Activate(15)),
            Some(Command::Open(source.clone(), 15))
        );
        assert_eq!(inbox.command(Outcome::Activate(13)), None);
        assert_eq!(inbox.command(Outcome::Remove(18)), None);
        assert_eq!(
            inbox.command(Outcome::Remove(13)),
            Some(Command::Dismiss(source.clone(), vec![13]))
        );
        let clear = inbox.command(Outcome::Clear);
        inbox.items.insert(0, item(16, true));
        inbox.source.owner = ":1.53".into();
        assert_eq!(clear, Some(Command::Dismiss(source, vec![15, 13])));
        assert_eq!(Inbox::default().command(Outcome::Clear), None);
    }

    #[test]
    fn a_burst_queues_one_read_and_does_not_keep_the_worker_alive_on_close() {
        let (send, recv) = mpsc::channel();
        let send = Arc::new(send);
        let queue = Arc::downgrade(&send);
        let dirty = AtomicBool::new(false);
        for _ in 0..50 {
            assert!(request(&queue, &dirty));
        }
        assert_eq!(recv.try_recv(), Ok(Command::Read));
        assert!(recv.try_recv().is_err());
        dirty.store(false, Ordering::Release);
        assert!(request(&queue, &dirty));
        assert_eq!(recv.try_recv(), Ok(Command::Read));
        drop(send);
        assert!(!request(&queue, &dirty));
        assert_eq!(recv.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    }
}
