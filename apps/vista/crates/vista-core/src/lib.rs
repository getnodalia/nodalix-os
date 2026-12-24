//! What Vista (the preview window) decides without drawing anything: which kind of preview a
//! file gets, how much of a text file is read, and which files the arrow keys flip through.

pub mod info;
pub mod kind;
pub mod lazy;
pub mod pdfgeom;
pub mod pdfpages;
pub mod playlist;
pub mod print;
pub mod raster;
pub mod text;
pub mod trim;

pub use kind::{classify, Kind};
pub use playlist::Playlist;
