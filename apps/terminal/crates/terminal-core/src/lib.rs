//! What Nodalix Terminal knows without drawing anything: how it was started, what it remembers
//! between runs, which shell it starts, and the terminal itself: the program, the screen it draws
//! (on the emulation of Alacritty) and what it receives for keys and the mouse.

pub mod args;
pub mod boxes;
pub mod colors;
pub mod cwd;
pub mod input;
pub mod keys;
pub mod links;
pub mod panes;
pub mod session;
pub mod settings;
pub mod shell;
pub mod split;

pub use alacritty_terminal;

pub use args::{parse_args, Launch, ParseError};
pub use settings::{zoom_step, Appearance, CursorShape, Settings};
