use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use gio::prelude::*;
use soup::prelude::*;

use crate::cache::{self, Entry};

/// More than any answer we ask for; past it something is wrong.
const LIMIT: usize = 8 * 1024 * 1024;
const MONTH: Duration = Duration::from_secs(30 * 24 * 3600);

/// How one service wants to be treated.
#[derive(Clone, Copy, Debug)]
pub struct Rules {
    /// How long an answer is fresh when the server does not say.
    pub fresh: Duration,
    /// The least time between two requests to the same host.
    pub gap: Duration,
}

#[derive(Debug)]
pub struct Reply {
    pub body: Vec<u8>,
    /// The network or the server failed and this is what was kept from before.
    pub stale: bool,
}

#[derive(Debug)]
pub enum Error {
    /// The address could not be understood.
    Address(String),
    /// No answer: no network, no such host, too slow.
    Network(String),
    /// The server said no.
    Refused(u32),
    TooBig,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Address(a) => write!(f, "{a}"),
            Self::Network(e) => write!(f, "{e}"),
            Self::Refused(code) => write!(f, "HTTP {code}"),
            Self::TooBig => write!(f, "the answer is too big"),
        }
    }
}

impl std::error::Error for Error {}

/// Requests made from the main loop, without blocking it.
pub struct Client {
    session: soup::Session,
    dir: PathBuf,
    /// When each host may next be asked.
    turns: RefCell<HashMap<String, Instant>>,
}

impl Client {
    /// `app` names the caller: `Weather`, `Maps`.
    pub fn new(app: &str) -> Self {
        Self::keeping_in(app, Self::directory(app))
    }

    fn directory(app: &str) -> PathBuf {
        glib::user_cache_dir()
            .join("nodalix")
            .join(app.to_lowercase())
    }

    /// Read a previous answer without creating a session or initiating I/O on the network.
    pub fn cached(app: &str, address: &str) -> Option<Reply> {
        let entry = cache::read(&cache::path(&Self::directory(app), address))?;
        if entry.body.len() > LIMIT {
            return None;
        }
        Some(Reply {
            stale: entry.expires <= cache::now(),
            body: entry.body,
        })
    }

    pub fn keeping_in(app: &str, dir: PathBuf) -> Self {
        cache::prune(&dir, MONTH);
        let session = soup::Session::builder()
            .user_agent(crate::user_agent(app))
            .timeout(20)
            .build();
        Self {
            session,
            dir,
            turns: RefCell::default(),
        }
    }

    /// The answer to `address`: from the cache while it is fresh, from the server otherwise,
    /// and from the cache again, marked stale, if the server cannot be reached.
    pub async fn get(&self, address: &str, rules: Rules) -> Result<Reply, Error> {
        let path = cache::path(&self.dir, address);
        let kept = cache::read(&path);
        if let Some(entry) = &kept {
            if entry.expires > cache::now() {
                return Ok(Reply {
                    body: entry.body.clone(),
                    stale: false,
                });
            }
        }
        match self.ask(address, rules, kept.as_ref()).await {
            Ok(entry) => {
                if let Err(error) = cache::write(&path, &entry) {
                    glib::g_warning!("nodalix", "{}: {error}", path.display());
                }
                Ok(Reply {
                    body: entry.body,
                    stale: false,
                })
            }
            Err(error) => match kept {
                Some(entry) => Ok(Reply {
                    body: entry.body,
                    stale: true,
                }),
                None => Err(error),
            },
        }
    }

    async fn wait_turn(&self, host: String, gap: Duration) {
        let now = Instant::now();
        let turn = {
            let mut turns = self.turns.borrow_mut();
            let turn = turns.get(&host).map_or(now, |t| (*t).max(now));
            turns.insert(host, turn + gap);
            turn
        };
        if turn > now {
            glib::timeout_future(turn - now).await;
        }
    }

    async fn ask(&self, address: &str, rules: Rules, kept: Option<&Entry>) -> Result<Entry, Error> {
        let message =
            soup::Message::new("GET", address).map_err(|_| Error::Address(address.to_string()))?;
        let host = message
            .uri()
            .and_then(|u| u.host())
            .map_or_else(String::new, |h| h.to_string());
        if let (Some(headers), Some(entry)) = (message.request_headers(), kept) {
            if !entry.last_modified.is_empty() {
                headers.replace("If-Modified-Since", &entry.last_modified);
            }
        }
        self.wait_turn(host, rules.gap).await;
        let network = |e: glib::Error| Error::Network(e.message().to_string());
        let stream = self
            .session
            .send_future(&message, glib::Priority::DEFAULT)
            .await
            .map_err(network)?;
        let mut body = Vec::new();
        loop {
            let chunk = stream
                .read_bytes_future(64 * 1024, glib::Priority::DEFAULT)
                .await
                .map_err(network)?;
            if chunk.is_empty() {
                break;
            }
            body.extend_from_slice(&chunk);
            if body.len() > LIMIT {
                return Err(Error::TooBig);
            }
        }
        let status = message.property::<u32>("status-code");
        let headers = message.response_headers();
        let header = |name: &str| headers.as_ref().and_then(|h| h.one(name));
        let expires = header("Expires")
            .and_then(|v| soup::date_time_new_from_http_string(&v))
            .map(|d| d.to_unix());
        let expires = cache::expiry(
            cache::now(),
            header("Cache-Control").as_deref(),
            expires,
            rules.fresh,
        );
        match (status, kept) {
            (304, Some(entry)) => Ok(Entry {
                expires,
                ..entry.clone()
            }),
            (200..=299, _) => Ok(Entry {
                expires,
                last_modified: header("Last-Modified").map_or_else(String::new, |s| s.to_string()),
                body,
            }),
            (status, _) => Err(Error::Refused(status)),
        }
    }
}
