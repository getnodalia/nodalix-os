//! What the Store knows, with no interface in it: apps from every source in one shape, Flathub's
//! catalogue as flatpak downloads it, searching everything at once and the web apps of Brújula.

pub mod appstream;
pub mod catalog;
pub mod flathub;
pub mod links;
pub mod model;
pub mod permissions;
pub mod popular;
pub mod webapps;
