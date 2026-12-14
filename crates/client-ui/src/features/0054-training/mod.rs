mod input;
mod state;
mod view;
pub use input::open_key;
pub use state::{Intent, Panel};
pub use view::panel_text;
mod protocol;
pub use protocol::{apply, request};

#[path = "../0604-offline-training-choice/protocol.rs"]
mod choice_protocol;
#[path = "../0604-offline-training-choice/view.rs"]
mod choice_view;
pub use choice_protocol::{choose, compare};
pub use choice_view::choice_buttons;

#[cfg(test)]
mod tests;
