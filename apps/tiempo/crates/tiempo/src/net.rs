//! The services, asked from a thread of their own so that the window never waits.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use nodalix_nui::ui;
use nodalix_online::location::{self, Accuracy};
use nodalix_online::places::{self, Place, Problem};
use nodalix_online::{encode, services, Client, Rules};
use tiempo_core::{Forecast, Sun};

const FORECAST: Rules = Rules {
    fresh: Duration::from_secs(30 * 60),
    gap: Duration::from_millis(100),
};
const SUN: Rules = Rules {
    fresh: Duration::from_secs(24 * 3600),
    gap: Duration::from_millis(100),
};

pub enum Job {
    /// The forecast of a place; `zone` is its clock, for the sun's day.
    Fetch {
        key: String,
        place: Place,
        zone: glib::TimeZone,
    },
    Search(String),
    /// Where the computer is; `asked` when the person did, and so wants to see it.
    Locate {
        asked: bool,
    },
}

pub struct Fetched {
    pub forecast: Forecast,
    pub sun: Option<Sun>,
    /// From before, because the service could not be reached.
    pub stale: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// Switched off in `services.ini`.
    Off,
    Unreachable,
}

pub enum Event {
    Fetched {
        key: String,
        fetched: Result<Box<Fetched>, Trouble>,
    },
    Found {
        query: String,
        found: Result<Vec<Place>, Trouble>,
    },
    Located {
        asked: bool,
        /// `None` when the computer would not say.
        place: Option<Place>,
    },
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

thread_local! {
    static CLIENT: RefCell<Option<(Rc<Client>, Teller)>> = const { RefCell::new(None) };
}

fn language() -> &'static str {
    if nodalix_base::spanish() {
        "es"
    } else {
        "en"
    }
}

async fn fetch(
    client: &Client,
    place: &Place,
    zone: &glib::TimeZone,
) -> Result<Box<Fetched>, Trouble> {
    let base = services::address(services::WEATHER).ok_or(Trouble::Off)?;
    // MET asks for no more than four decimals.
    let spot = format!("lat={:.4}&lon={:.4}", place.latitude, place.longitude);
    let reply = client
        .get(&format!("{base}?{spot}"), FORECAST)
        .await
        .map_err(|error| {
            eprintln!("weather: forecast: {error}");
            Trouble::Unreachable
        })?;
    let forecast = tiempo_core::parse(&reply.body).map_err(|error| {
        eprintln!("weather: forecast: {error}");
        Trouble::Unreachable
    })?;
    // Sunrise and sunset are a nicety: without them the forecast still stands.
    let mut sun = None;
    let today =
        glib::DateTime::now(zone).and_then(|d| Ok((d.format("%Y-%m-%d")?, d.format("%:z")?)));
    if let (Some(base), Ok((date, offset))) = (services::address(services::SUN), today) {
        let address = format!("{base}?{spot}&date={date}&offset={}", encode(&offset));
        if let Ok(reply) = client.get(&address, SUN).await {
            sun = tiempo_core::parse_sun(&reply.body).ok();
        }
    }
    Ok(Box::new(Fetched {
        forecast,
        sun,
        stale: reply.stale,
    }))
}

async fn locate(client: &Client, app: &str) -> Option<Place> {
    let fix = location::locate(app, Accuracy::City)
        .await
        .map_err(|error| eprintln!("weather: location: {error}"))
        .ok()?;
    let named = places::reverse(client, fix.latitude, fix.longitude, 10, language())
        .await
        .ok()
        .flatten();
    Some(Place {
        name: named.as_ref().map_or_else(
            || crate::i18n::tr("My location").to_string(),
            |p| p.name.clone(),
        ),
        detail: named
            .as_ref()
            .map_or_else(String::new, |p| p.detail.clone()),
        latitude: fix.latitude,
        longitude: fix.longitude,
        country: named.map_or_else(String::new, |p| p.country),
    })
}

async fn run(client: Rc<Client>, teller: Teller, job: Job) {
    let event = match job {
        Job::Fetch { key, place, zone } => Event::Fetched {
            key,
            fetched: fetch(&client, &place, &zone).await,
        },
        Job::Search(query) => {
            let found = places::search(&client, &query, language())
                .await
                .map_err(|problem| match problem {
                    Problem::Off => Trouble::Off,
                    Problem::Request(_) | Problem::Unreadable(_) => Trouble::Unreachable,
                });
            Event::Found { query, found }
        }
        Job::Locate { asked } => Event::Located {
            asked,
            place: locate(&client, crate::APP_ID).await,
        },
    };
    teller.tell(event);
}

pub struct Net {
    context: glib::MainContext,
}

impl Net {
    pub fn start(window: ui::Context) -> (Self, mpsc::Receiver<Event>) {
        let context = glib::MainContext::new();
        let (events, receive) = mpsc::channel();
        let teller = Teller { events, window };
        let run = context.clone();
        std::thread::spawn(move || {
            let inner = run.clone();
            let ran = run.with_thread_default(move || {
                CLIENT.set(Some((Rc::new(Client::new("Weather")), teller)));
                glib::MainLoop::new(Some(&inner), false).run();
            });
            if let Err(error) = ran {
                eprintln!("weather: {error}");
            }
        });
        (Self { context }, receive)
    }

    /// Hands a job to the thread. They are answered as each one finishes.
    pub fn send(&self, job: Job) {
        // Spawned rather than invoked: it must never run on the caller's thread.
        drop(self.context.spawn(async move {
            CLIENT.with_borrow(|ready| {
                if let Some((client, teller)) = ready {
                    glib::spawn_future_local(run(client.clone(), teller.clone(), job));
                }
            });
        }));
    }
}
