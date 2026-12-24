//! Evolution Data Server, and the files to import, from a thread of their own, so that the window
//! never waits for them.

use std::rc::Rc;
use std::sync::mpsc;

use calendario_core::events_in;
use nodalix_nui::ui;
use nodalix_nui::worker::{self, Teller, Worker};
use nodalix_pim::eds::{Eds, Error, Kind, Snapshot, Source};
use nodalix_pim::live::Live;

/// A file to import larger than this is not a calendar file anyone made by hand or exported.
const IMPORT_LIMIT: u64 = 4 * 1024 * 1024;

/// Something to do with the calendars.
#[derive(Clone)]
pub enum Job {
    Load,
    Create {
        calendar: String,
        component: String,
    },
    /// `one` changes a single occurrence of a series.
    Modify {
        calendar: String,
        component: String,
        one: bool,
    },
    /// The series gets a new schedule, so the occurrences changed by hand go first.
    Reschedule {
        calendar: String,
        uid: String,
        changed: Vec<String>,
        master: String,
    },
    /// Adds it to the other calendar and only then takes it from this one.
    Move {
        from: String,
        to: String,
        uid: String,
        master: String,
        changed: Vec<String>,
    },
    /// The whole series when `rid` is empty.
    Remove {
        calendar: String,
        uid: String,
        rid: String,
    },
    SetShown {
        calendar: Source,
        shown: bool,
    },
    NewCalendar {
        name: String,
        color: String,
    },
    EditCalendar {
        calendar: Source,
        name: String,
        color: String,
    },
    DeleteCalendar(Source),
    /// Reads an `.ics` file, given as a path or an address.
    ReadFile(String),
    Import {
        calendar: String,
        components: Vec<String>,
    },
}

/// What the thread has to say.
pub enum Event {
    Loaded(Box<Snapshot>),
    ReadFailed(String),
    WriteFailed(String),
    /// The events of a file that was asked to be read.
    Found(Vec<String>),
    /// A file that could not be read, with why.
    BadFile(String),
}

fn read_file(argument: &str) -> Result<Vec<String>, String> {
    use gio::prelude::*;
    let file = gio::File::for_commandline_arg(argument);
    let told = |error: glib::Error| error.message().to_string();
    let size = file
        .query_info(
            "standard::size",
            gio::FileQueryInfoFlags::NONE,
            gio::Cancellable::NONE,
        )
        .map_err(told)?
        .size();
    if u64::try_from(size).unwrap_or(u64::MAX) > IMPORT_LIMIT {
        return Err(argument.to_string());
    }
    let (bytes, _) = file.load_contents(gio::Cancellable::NONE).map_err(told)?;
    Ok(events_in(&String::from_utf8_lossy(&bytes)))
}

struct State {
    live: Rc<Live>,
    teller: Teller<Event>,
}

impl State {
    fn run(&self, job: Job) {
        let written = match job {
            Job::Load => return self.live.load(),
            Job::ReadFile(argument) => {
                return self.teller.tell(match read_file(&argument) {
                    Ok(found) => Event::Found(found),
                    Err(error) => Event::BadFile(error),
                })
            }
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
    let kind = Kind::Events;
    match job {
        Job::Load | Job::ReadFile(_) => Ok(()),
        Job::Create {
            calendar,
            component,
        } => eds.create(kind, &calendar, &component),
        Job::Modify {
            calendar,
            component,
            one,
        } => eds.modify(kind, &calendar, &component, one),
        Job::Reschedule {
            calendar,
            uid,
            changed,
            master,
        } => {
            for rid in &changed {
                eds.remove(kind, &calendar, &uid, rid)?;
            }
            eds.modify(kind, &calendar, &master, false)
        }
        Job::Move {
            from,
            to,
            uid,
            master,
            changed,
        } => {
            eds.create(kind, &to, &master)?;
            for component in &changed {
                eds.modify(kind, &to, component, true)?;
            }
            eds.remove(kind, &from, &uid, "")
        }
        Job::Remove { calendar, uid, rid } => eds.remove(kind, &calendar, &uid, &rid),
        Job::SetShown { calendar, shown } => eds.set_shown(kind, &calendar, shown),
        Job::NewCalendar { name, color } => eds.create_source(kind, &name, &color).map(|_| ()),
        Job::EditCalendar {
            calendar,
            name,
            color,
        } => eds.set_name_and_color(kind, &calendar, &name, &color),
        Job::DeleteCalendar(calendar) => eds.remove_source(&calendar),
        Job::Import {
            calendar,
            components,
        } => components
            .iter()
            .try_for_each(|c| eds.create(kind, &calendar, c)),
    }
}

pub struct Store {
    worker: Worker<State>,
}

impl Store {
    /// Starts the thread and reads the calendars.
    pub fn start(window: ui::Context) -> (Self, mpsc::Receiver<Event>) {
        let (teller, receive) = worker::teller(window);
        let worker = Worker::start(move |context| {
            let told = teller.clone();
            let live = Live::new(Kind::Events, context, move |read| {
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
