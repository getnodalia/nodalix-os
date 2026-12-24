//! Evolution Data Server from a thread of its own, so that the window never waits for it.

use std::rc::Rc;
use std::sync::mpsc;

use nodalix_nui::ui;
use nodalix_nui::worker::{self, Teller, Worker};
use nodalix_pim::eds::{Eds, Error, Kind, Snapshot, Source};
use nodalix_pim::live::Live;

/// Something to do with the lists.
#[derive(Clone)]
pub enum Job {
    Load,
    Create {
        list: String,
        component: String,
    },
    Modify {
        list: String,
        component: String,
    },
    /// Adds it to the other list and only then takes it from this one.
    Move {
        from: String,
        to: String,
        uid: String,
        component: String,
    },
    Remove {
        list: String,
        uid: String,
    },
    NewList {
        name: String,
        color: String,
    },
    EditList {
        list: Source,
        name: String,
        color: String,
    },
    DeleteList(Source),
}

/// What the thread has to say.
pub enum Event {
    Loaded(Box<Snapshot>),
    ReadFailed(String),
    WriteFailed(String),
}

struct State {
    live: Rc<Live>,
    teller: Teller<Event>,
}

impl State {
    fn run(&self, job: Job) {
        let written = match job {
            Job::Load => return self.live.load(),
            job => self.live.eds().and_then(|eds| write(&eds, job)),
        };
        if let Err(error) = written {
            self.teller.tell(Event::WriteFailed(error.0));
            // What the window shows may be ahead of what was written.
            self.live.load();
        }
    }
}

fn write(eds: &Eds, job: Job) -> Result<(), Error> {
    let kind = Kind::Tasks;
    match job {
        Job::Load => Ok(()),
        Job::Create { list, component } => eds.create(kind, &list, &component),
        Job::Modify { list, component } => eds.modify(kind, &list, &component, false),
        Job::Move {
            from,
            to,
            uid,
            component,
        } => {
            eds.create(kind, &to, &component)?;
            eds.remove(kind, &from, &uid, "")
        }
        Job::Remove { list, uid } => eds.remove(kind, &list, &uid, ""),
        Job::NewList { name, color } => eds.create_source(kind, &name, &color).map(|_| ()),
        Job::EditList { list, name, color } => eds.set_name_and_color(kind, &list, &name, &color),
        Job::DeleteList(list) => eds.remove_source(&list),
    }
}

pub struct Store {
    worker: Worker<State>,
}

impl Store {
    /// Starts the thread and reads the lists.
    pub fn start(window: ui::Context) -> (Self, mpsc::Receiver<Event>) {
        let (teller, receive) = worker::teller(window);
        let worker = Worker::start(move |context| {
            let told = teller.clone();
            let live = Live::new(Kind::Tasks, context, move |read| {
                told.tell(match read {
                    Ok(snapshot) => Event::Loaded(Box::new(snapshot)),
                    Err(error) => Event::ReadFailed(error.to_string()),
                });
            });
            State { live, teller }
        });
        let store = Self { worker };
        store.send(Job::Load);
        (store, receive)
    }

    /// Hands a job to the thread. They are done one at a time, in the order sent.
    pub fn send(&self, job: Job) {
        self.worker.send(move |state| state.run(job));
    }
}
