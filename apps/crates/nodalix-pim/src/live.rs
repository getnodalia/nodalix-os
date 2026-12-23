//! A connection to Evolution Data Server that stays up to date: it reads all of one kind, and
//! reads again when the server says something changed. It belongs to the thread whose main
//! context it was made with.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use crate::eds::{Eds, Error, Kind, Snapshot};

pub struct Live {
    kind: Kind,
    context: glib::MainContext,
    eds: RefCell<Option<Rc<Eds>>>,
    watching: RefCell<Vec<gio::SignalSubscription>>,
    /// A reload is already waiting.
    due: Cell<bool>,
    read: Box<dyn Fn(Result<Snapshot, Error>)>,
}

impl Live {
    /// `read` is told what each reading found.
    pub fn new(
        kind: Kind,
        context: &glib::MainContext,
        read: impl Fn(Result<Snapshot, Error>) + 'static,
    ) -> Rc<Self> {
        Rc::new(Self {
            kind,
            context: context.clone(),
            eds: RefCell::new(None),
            watching: RefCell::new(Vec::new()),
            due: Cell::new(false),
            read: Box::new(read),
        })
    }

    /// The connection, made the first time it is asked for.
    pub fn eds(&self) -> Result<Rc<Eds>, Error> {
        if let Some(eds) = self.eds.borrow().clone() {
            return Ok(eds);
        }
        let eds = Rc::new(Eds::connect()?);
        *self.eds.borrow_mut() = Some(eds.clone());
        Ok(eds)
    }

    pub fn load(self: &Rc<Self>) {
        let read = self.eds().and_then(|eds| {
            if self.watching.borrow().is_empty() {
                let weak = Rc::downgrade(self);
                *self.watching.borrow_mut() = eds.watch(move || {
                    if let Some(live) = weak.upgrade() {
                        live.changed();
                    }
                });
            }
            eds.snapshot(self.kind)
        });
        (self.read)(read);
    }

    /// Many signals arrive for one change: they are read once, a moment later.
    fn changed(self: &Rc<Self>) {
        if self.due.replace(true) {
            return;
        }
        let live = self.clone();
        self.context.spawn_local(async move {
            glib::timeout_future(Duration::from_millis(300)).await;
            live.due.set(false);
            live.load();
        });
    }
}
