//! What the calculator computes, without drawing anything. An expression is typed the way it is
//! written (`2 + 3 × (4 − 1)`, `sqrt(2)`, `15% of`… no: `200 + 10%`), parsed and evaluated here;
//! nothing in it panics, whatever the text.

mod convert;
mod eval;
mod format;
mod lexer;

pub use convert::{convert, Category, Unit, CATEGORIES};
pub use eval::{evaluate, Angle, Error};
pub use format::format_number;
