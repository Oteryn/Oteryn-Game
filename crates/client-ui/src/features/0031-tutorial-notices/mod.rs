//! Tutorial and server-save notices retained for reopening from play.
mod input;
mod protocol;
mod state;
mod view;
pub use input::open_key;
pub use protocol::apply;
pub use state::{GuideProgress, NoticePanel};
pub use view::{hint_text, panel_text};
#[cfg(test)]
mod tests;
