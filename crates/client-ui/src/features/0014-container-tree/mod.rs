//! Browse live carried and ground containers. Depot browsing is a separate server task.
#[path = "state/bulk.rs"]
mod bulk;
pub use bulk::BulkMove;
#[path = "../0514-corpse-container-48/state.rs"]
mod corpse;
pub mod input;
#[path = "../0606-container-pages/protocol.rs"]
pub mod pages;
pub mod protocol;
mod state;
pub mod view;
pub use state::ContainerPanel;
#[cfg(test)]
mod tests;
