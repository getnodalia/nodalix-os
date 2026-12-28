//! The services, asked from a thread of their own so that the window never waits.

use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use nodalix_nui::ui;
use nodalix_nui::worker::{self, Teller, Worker};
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

struct State {
    client: Rc<Client>,
    teller: Teller<Event>,
}

fn language() -> &'static str {
    if nodalix_base::spanish() {
        "es"
    } else {
        "en"
    }
}

fn spot(place: &Place) -> String {
    // MET asks for no more than four decimals.
    format!("lat={:.4}&lon={:.4}", place.latitude, place.longitude)
}

/// A missing client is deliberately cache-only. The clock must never send a
/// geolocation fix to the network or prompt for a location on its own.
pub(crate) async fn forecast(
    client: Option<&Client>,
    place: &Place,
) -> Result<(Forecast, bool), Trouble> {
    let base = services::address(services::WEATHER).ok_or(Trouble::Off)?;
    let address = format!("{base}?{}", spot(place));
    let reply = match client {
        Some(client) => client.get(&address, FORECAST).await.map_err(|error| {
            eprintln!("weather: forecast: {error}");
            Trouble::Unreachable
        })?,
        None => Client::cached("Weather", &address).ok_or(Trouble::Unreachable)?,
    };
    let data = tiempo_core::parse(&reply.body).map_err(|error| {
        eprintln!("weather: forecast: {error}");
        Trouble::Unreachable
    })?;
    Ok((data, reply.stale))
}

async fn fetch(
    client: &Client,
    place: &Place,
    zone: &glib::TimeZone,
) -> Result<Box<Fetched>, Trouble> {
    let (forecast, stale) = forecast(Some(client), place).await?;
    let spot = spot(place);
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
        stale,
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

async fn run(client: Rc<Client>, teller: Teller<Event>, job: Job) {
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
    worker: Worker<State>,
}

impl Net {
    pub fn start(window: ui::Context) -> (Self, mpsc::Receiver<Event>) {
        let (teller, receive) = worker::teller(window);
        let worker = Worker::start(move |_| State {
            client: Rc::new(Client::new("Weather")),
            teller,
        });
        (Self { worker }, receive)
    }

    /// Hands a job to the thread. They are answered as each one finishes.
    pub fn send(&self, job: Job) {
        self.worker.send(move |state| {
            glib::spawn_future_local(run(state.client.clone(), state.teller.clone(), job));
        });
    }
}
