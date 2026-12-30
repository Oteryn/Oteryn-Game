//! Timings of the player's commands and files, taken by the game logic and shown by the window.
//! Nothing here knows the window, so the game logic stays free of it.
pub(crate) mod actions;
mod exchanges;
pub(crate) mod io_stats;
pub(crate) use exchanges::{exchange, take_exchanges};
pub(crate) use io_stats::timed;
