//! Timings of the player's commands and files, taken by the game logic and shown by the window.
//! Nothing here knows the window, so the game logic stays free of it.
pub mod actions;
mod exchanges;
pub mod io_stats;
pub use exchanges::{exchange, take_exchanges};
pub use io_stats::timed;
