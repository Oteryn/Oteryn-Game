//! Server-owned dialog identities with acknowledgement-driven client state.
mod protocol;
mod state;
mod view;
pub use oteryn_client_runtime::server_modal::{Answer, Dialog, Image, Reply};
pub use protocol::{answer, answer_with, apply_result, hireling_store, keyboard_button, query};
pub use state::{Panel, Pending, TerminalReplies};
pub use view::panel_text;
#[cfg(test)]
mod tests;
#[cfg(test)]
#[path = "tests/s07_replay.rs"]
mod s07_replay;
