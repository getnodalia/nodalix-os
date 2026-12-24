//! The services, asked from a thread of their own so that the window never waits.

use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use mapas_core::mercator::Tile;
use mapas_core::route::{self, Mode, Route};
use nodalix_nui::ui;
use nodalix_nui::worker::{self, Teller, Worker};
use nodalix_online::location::{self, Accuracy};
use nodalix_online::places::{self, Place, Problem};
use nodalix_online::{services, Client, Error, Rules};

/// OpenStreetMap asks that tiles be kept for at least a week.
const TILES: Rules = Rules {
    fresh: Duration::from_secs(7 * 24 * 3600),
    gap: Duration::ZERO,
};

/// FOSSGIS asks for no more than one request a second.
const ROUTES: Rules = Rules {
    fresh: Duration::from_secs(3600),
    gap: Duration::from_millis(1100),
};

/// One end of a route.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum End {
    From,
    To,
}

#[derive(Debug)]
pub enum Job {
    Tile(Tile),
    Search {
        words: String,
        end: Option<End>,
    },
    /// What is at a point; `ticket` tells the answers apart.
    Name {
        latitude: f64,
        longitude: f64,
        ticket: u64,
    },
    /// Where the computer is, to show it.
    Locate,
    /// A route, from where the computer is when `from` is `None`.
    Route {
        turn: u64,
        mode: Mode,
        from: Option<(f64, f64)>,
        to: (f64, f64),
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Trouble {
    /// Switched off in `services.ini`.
    Off,
    Unreachable,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NoRoute {
    Off,
    NoLocation,
    NoWay,
    Unreachable,
}

pub enum Event {
    Tile {
        tile: Tile,
        image: Option<ui::ColorImage>,
    },
    Found {
        end: Option<End>,
        found: Result<Vec<Place>, Trouble>,
    },
    Named {
        ticket: u64,
        place: Option<Place>,
    },
    /// `None` when the computer would not say.
    Me(Option<(f64, f64)>),
    Route {
        turn: u64,
        /// Where the computer turned out to be, when the route starts there.
        me: Option<(f64, f64)>,
        route: Result<Box<Route>, NoRoute>,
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

fn picture(body: &[u8]) -> Option<ui::ColorImage> {
    let decoded = image::load_from_memory(body).ok()?.to_rgba8();
    let size = [decoded.width() as usize, decoded.height() as usize];
    // A tile is 256 pixels, or twice that: anything bigger is not one.
    (size[0] <= 1024 && size[1] <= 1024)
        .then(|| ui::ColorImage::from_rgba_unmultiplied(size, decoded.as_raw()))
}

async fn tile(client: &Client, (z, x, y): Tile) -> Option<ui::ColorImage> {
    let address = services::address(services::TILES)?
        .replace("{z}", &z.to_string())
        .replace("{x}", &x.to_string())
        .replace("{y}", &y.to_string());
    let reply = client.get(&address, TILES).await.ok()?;
    picture(&reply.body)
}

async fn locate() -> Option<(f64, f64)> {
    location::locate(crate::APP_ID, Accuracy::Exact)
        .await
        .map_err(|error| eprintln!("maps: location: {error}"))
        .ok()
        .map(|fix| (fix.latitude, fix.longitude))
}

async fn route(
    client: &Client,
    mode: Mode,
    from: (f64, f64),
    to: (f64, f64),
) -> Result<Box<Route>, NoRoute> {
    let base = services::address(services::ROUTER).ok_or(NoRoute::Off)?;
    let reply = client
        .get(&route::address(&base, mode, from, to), ROUTES)
        .await;
    let found = match reply {
        Ok(reply) => route::parse(&reply.body),
        // OSRM says "no route between these" with status 400.
        Err(Error::Refused(400)) => Ok(None),
        Err(error) => Err(error.to_string()),
    };
    match found {
        Ok(Some(found)) => Ok(Box::new(found)),
        Ok(None) => Err(NoRoute::NoWay),
        Err(error) => {
            eprintln!("maps: route: {error}");
            Err(NoRoute::Unreachable)
        }
    }
}

async fn run(client: Rc<Client>, teller: Teller<Event>, job: Job) {
    let event = match job {
        Job::Tile(at) => Event::Tile {
            tile: at,
            image: tile(&client, at).await,
        },
        Job::Search { words, end } => {
            let found = places::search(&client, &words, language())
                .await
                .map_err(|problem| match problem {
                    Problem::Off => Trouble::Off,
                    Problem::Request(_) | Problem::Unreadable(_) => Trouble::Unreachable,
                });
            Event::Found { end, found }
        }
        Job::Name {
            latitude,
            longitude,
            ticket,
        } => Event::Named {
            ticket,
            place: places::reverse(&client, latitude, longitude, 18, language())
                .await
                .ok()
                .flatten(),
        },
        Job::Locate => Event::Me(locate().await),
        Job::Route {
            turn,
            mode,
            from,
            to,
        } => {
            let (from, me) = match from {
                Some(from) => (Some(from), None),
                None => {
                    let me = locate().await;
                    (me, me)
                }
            };
            let route = match from {
                Some(from) => route(&client, mode, from, to).await,
                None => Err(NoRoute::NoLocation),
            };
            Event::Route { turn, me, route }
        }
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
            client: Rc::new(Client::new("Maps")),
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
