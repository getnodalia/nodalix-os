//! What Weather and Maps ask of the network, and the rules of the free services they ask it of:
//! every request says which app is asking, an answer is kept for as long as the server allows
//! (and shown when the network is gone), requests to one host are spaced out, and every service
//! can be pointed elsewhere or switched off in `services.ini`.

mod cache;
mod client;
pub mod location;
pub mod places;
pub mod services;

pub use client::{Client, Error, Reply, Rules};

/// How requests introduce themselves, as the services ask: the app and where to find us.
pub fn user_agent(app: &str) -> String {
    format!(
        "Nodalix{app}/{} (+https://github.com/getnodalia/nodalix-os)",
        env!("CARGO_PKG_VERSION")
    )
}

/// `text` made safe to put in the query of an address.
pub fn encode(text: &str) -> String {
    glib::Uri::escape_string(text, None, false).to_string()
}
