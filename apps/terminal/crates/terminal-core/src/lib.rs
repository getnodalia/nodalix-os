//! What Nodalix Terminal knows without drawing anything: how it was started, what it remembers
//! between runs, which shell it starts and where a shell says it is.

pub mod args;
pub mod cwd;
pub mod keys;
pub mod panes;
pub mod settings;
pub mod shell;

pub use args::{parse_args, Launch, ParseError};
pub use settings::{zoom_step, Appearance, CursorShape, Settings};
