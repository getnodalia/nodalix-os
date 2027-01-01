// SPDX-License-Identifier: GPL-3.0-or-later
//! The dock follows changes made by other parts of the desktop.
pub use nodalix_shell::pins::{read, write};
use nodalix_shell::{
    pins::PATH,
    toolkit::reexports::calloop::channel::Channel,
    watch::{self, Watch},
};

pub fn watch() -> Option<(Watch, Channel<()>)> {
    watch::lines("dconf", &["watch", PATH])
}
