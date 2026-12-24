//! Calendars and task lists, without GTK.
//!
//! The data lives in Evolution Data Server, the same place GNOME Shell's date menu and the Nodalix
//! iCloud calendar bridge read it from, so what is written here shows up there and syncs with the
//! accounts the person already has.

pub mod date;
pub mod eds;
pub mod event;
pub mod ical;
pub mod live;
pub mod quick;
pub mod recur;
pub mod task;
pub mod when;
