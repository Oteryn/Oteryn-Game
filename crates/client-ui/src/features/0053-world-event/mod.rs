//! Server-owned world-event query panel (Ctrl+N).
mod input;
mod protocol;
mod state;
mod view;
pub use input::open_key;
pub use protocol::{apply_result, request};
pub use state::WorldEventPanel;
pub use view::panel_text;
#[cfg(test)]
#[path = "tests/e2e_w05d.rs"]
mod e2e_w05d;
#[cfg(test)]
mod tests;
