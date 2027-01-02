// SPDX-License-Identifier: GPL-3.0-or-later
//! The dock follows changes made by other parts of the desktop.
pub use nodalix_shell::pins::{snapshot, write};
use nodalix_shell::{
    pins::ROOT,
    toolkit::reexports::calloop::channel::Channel,
    watch::{self, Watch},
};

pub fn watch() -> Option<(Watch, Channel<()>)> {
    watch::matching("dconf", &["watch", ROOT], |line| line.starts_with(ROOT))
}
