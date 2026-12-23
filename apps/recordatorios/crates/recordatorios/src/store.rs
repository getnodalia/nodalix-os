//! Evolution Data Server from a thread of its own, so that the window never waits for it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc;

use nodalix_nui::ui;
use nodalix_pim::eds::{Eds, Error, Kind, Snapshot, Source};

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

#[derive(Clone)]
struct Teller {
    events: mpsc::Sender<Event>,
    window: ui::Context,
}

impl Teller {
    fn tell(&self, event: Event) {
        if self.events.send(event).is_ok() {
            self.window.request_repaint();
        }
    }
}

struct Worker {
    teller: Teller,
    context: glib::MainContext,
    eds: RefCell<Option<Rc<Eds>>>,
    watching: RefCell<Vec<gio::SignalSubscription>>,
    /// A reload is already waiting.
    due: Cell<bool>,
}

thread_local! {
    static WORKER: RefCell<Option<Rc<Worker>>> = const { RefCell::new(None) };
}

impl Worker {
    fn eds(&self) -> Result<Rc<Eds>, Error> {
        if let Some(eds) = self.eds.borrow().clone() {
            return Ok(eds);
        }
        let eds = Rc::new(Eds::connect()?);
        *self.eds.borrow_mut() = Some(eds.clone());
        Ok(eds)
    }

    fn load(self: &Rc<Self>) {
        let read = self.eds().and_then(|eds| {
            if self.watching.borrow().is_empty() {
                let weak = Rc::downgrade(self);
                *self.watching.borrow_mut() = eds.watch(move || {
                    if let Some(worker) = weak.upgrade() {
                        worker.changed();
                    }
                });
            }
            eds.snapshot(Kind::Tasks)
        });
        self.teller.tell(match read {
            Ok(snapshot) => Event::Loaded(Box::new(snapshot)),
            Err(error) => Event::ReadFailed(error.to_string()),
        });
    }

    /// Many signals arrive for one change: they are read once, a moment later.
    fn changed(self: &Rc<Self>) {
        if self.due.replace(true) {
            return;
        }
        let worker = self.clone();
        self.context.spawn_local(async move {
            glib::timeout_future(std::time::Duration::from_millis(300)).await;
            worker.due.set(false);
            worker.load();
        });
    }

    fn run(self: &Rc<Self>, job: Job) {
        let written = match job {
            Job::Load => return self.load(),
            job => self.eds().and_then(|eds| write(&eds, job)),
        };
        if let Err(error) = written {
            self.teller.tell(Event::WriteFailed(error.0));
            // What the window shows may be ahead of what was written.
            self.load();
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
    context: glib::MainContext,
}

impl Store {
    /// Starts the thread and reads the lists.
    pub fn start(window: ui::Context) -> (Self, mpsc::Receiver<Event>) {
        let context = glib::MainContext::new();
        let (events, receive) = mpsc::channel();
        let teller = Teller { events, window };
        let run = context.clone();
        std::thread::spawn(move || {
            let inner = run.clone();
            let ran = run.with_thread_default(move || {
                let worker = Rc::new(Worker {
                    teller,
                    context: inner.clone(),
                    eds: RefCell::new(None),
                    watching: RefCell::new(Vec::new()),
                    due: Cell::new(false),
                });
                WORKER.set(Some(worker));
                glib::MainLoop::new(Some(&inner), false).run();
            });
            if let Err(error) = ran {
                eprintln!("reminders: {error}");
            }
        });
        let store = Self { context };
        store.send(Job::Load);
        (store, receive)
    }

    /// Hands a job to the thread. They are done one at a time, in the order sent.
    pub fn send(&self, job: Job) {
        // Spawned rather than invoked: it must never run on the caller's thread.
        drop(self.context.spawn(async move {
            WORKER.with_borrow(|worker| {
                if let Some(worker) = worker {
                    worker.run(job);
                }
            });
        }));
    }
}
