mod input;
mod state;
mod view;
pub use input::open_key;
pub use state::{Intent, Panel, leadership_guild, successors};
pub use view::panel_text;
mod protocol;
pub use protocol::request;

#[cfg(test)]
mod tests;
